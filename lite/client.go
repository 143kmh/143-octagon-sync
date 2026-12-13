package main

import (
	"bufio"
	"bytes"
	"context"
	"crypto/sha256"
	_ "embed"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"time"
)

//go:embed main.lua
var lua string

const api = "https://143aim.club/api/octagon/desktop"
const secondary = "https://sync.143aim.club/api/octagon/desktop"

var tokenPattern = regexp.MustCompile("^[a-f0-9]{64}$")
var workshop = regexp.MustCompile("^[1-9][0-9]{0,19}$")
var errWait = errors.New("Очередь сохранена. Жду лимит запросов.")

func hash(s string) string { return fmt.Sprintf("%x", sha256.Sum256([]byte(s))) }
func dir(p string) bool    { st, e := os.Stat(p); return e == nil && st.IsDir() }
func file(p string) bool   { st, e := os.Lstat(p); return e == nil && st.Mode().IsRegular() }
func atomic(p, s string) error {
	f, e := os.CreateTemp(filepath.Dir(p), "lite-*")
	if e != nil {
		return e
	}
	defer os.Remove(f.Name())
	_, e = f.WriteString(s)
	err := f.Close()
	if e != nil {
		return e
	}
	if err != nil {
		return err
	}
	return os.Rename(f.Name(), p)
}
func resolve(p string) (string, string) {
	p = strings.Trim(strings.TrimSpace(p), "\"")
	if p == "" {
		return "", ""
	}
	if strings.EqualFold(filepath.Base(p), "OctagonLite") && file(filepath.Join(p, "Scripts", "main.lua")) {
		return "mod", p
	}
	if file(filepath.Join(p, "Mods", "mods.txt")) {
		return "install", p
	}
	if strings.EqualFold(filepath.Base(p), "Normal") || strings.EqualFold(filepath.Base(p), "Ranked") {
		p = filepath.Dir(p)
	}
	for _, s := range []string{p, filepath.Join(p, "Statistics"), filepath.Join(p, "Trainer", "Statistics"), filepath.Join(p, "Aimbeast", "Trainer", "Statistics")} {
		if dir(filepath.Join(s, "Normal")) || dir(filepath.Join(s, "Ranked")) {
			return "history", s
		}
	}
	return "", ""
}
func install(root string) (string, error) {
	p, err := filepath.EvalSymlinks(root)
	if err != nil {
		return "", err
	}
	if strings.Contains(strings.ToLower(filepath.ToSlash(p))+"/", "/steamapps/") {
		return "", errors.New("Выбери ue4ss отдельной копии вне steamapps.")
	}
	dest := filepath.Join(p, "Mods", "OctagonLite")
	if dir(dest) {
		data, e := os.ReadFile(filepath.Join(dest, "Scripts", "main.lua"))
		if e == nil && bytes.Contains(data, []byte("active.txt")) && bytes.Contains(data, []byte("FinalScore")) {
			return dest, nil
		}
		return "", errors.New("Перенеси старую папку OctagonLite из Mods перед установкой.")
	}
	if err = os.Mkdir(dest, 0700); err != nil {
		return "", err
	}
	scripts := filepath.Join(dest, "Scripts")
	if err = os.Mkdir(scripts, 0700); err != nil {
		return "", err
	}
	code := strings.ReplaceAll(lua, "__OCTAGON_DIR__", strconv.Quote(filepath.ToSlash(dest)))
	if err = atomic(filepath.Join(scripts, "main.lua"), code); err != nil {
		return "", err
	}
	return dest, atomic(filepath.Join(dest, "enabled.txt"), "")
}

type Task struct {
	Slot, Revision   int
	ScenarioId, Name string
	Score            *string
}
type Target struct {
	Slot, Revision  int
	Filename, Board string
}
type Fight struct {
	ID, ModPolicy string
	Week          int
	Cutoff        time.Time
	Scenarios     []Task
}
type Reply struct {
	Profile      struct{ Nickname string }
	Match        *Fight
	Targets      []Target
	State, Score string
}
type Body map[string]any
type Client struct {
	ctx                         context.Context
	token, path, mode, url, alt string
	report                      func(int, string)
	match                       *Fight
	targets                     []Target
	calls                       []time.Time
	seen                        map[string]string
	next, beat                  time.Time
	hud                         string
}
type httpCode int

func (h httpCode) Error() string {
	switch h {
	case 401:
		return "Проверь токен Octagon Sync."
	case 403:
		return "Доступ закрыт. Проверь соединение и профиль."
	case 409:
		return "Проверь дедлайн боя, таск и целостность истории."
	case 422:
		return "Сервер отклонил данные. Проверь режим и формат."
	case 429:
		return "Лимит запросов. Повтор через минуту."
	}
	return fmt.Sprintf("Ошибка сервера HTTP %d", h)
}

var web = &http.Client{Timeout: 8 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}

func (c *Client) call(body Body) (Reply, error) {
	var out Reply
	now := time.Now()
	for len(c.calls) > 0 && now.Sub(c.calls[0]) > 61*time.Second {
		c.calls = c.calls[1:]
	}
	if len(c.calls) >= 9 {
		return out, errWait
	}
	c.calls = append(c.calls, now)
	data, err := json.Marshal(body)
	if err != nil {
		return out, err
	}
	for i, addr := range []string{c.url, c.alt} {
		if addr == "" {
			break
		}
		req, e := http.NewRequestWithContext(c.ctx, "POST", addr, bytes.NewReader(data))
		if e != nil {
			return out, e
		}
		req.Header.Set("Authorization", "Bearer "+c.token)
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("User-Agent", "143-Octagon-Lite/0.5")
		r, e := web.Do(req)
		if e != nil {
			continue
		}
		raw, e := io.ReadAll(io.LimitReader(r.Body, 262144))
		r.Body.Close()
		if i == 0 && c.alt != "" && (r.StatusCode == 403 || r.StatusCode == 408 || r.StatusCode >= 500) {
			continue
		}
		if r.StatusCode != 200 {
			return out, httpCode(r.StatusCode)
		}
		if e != nil || !json.Valid(raw) || json.Unmarshal(raw, &out) != nil {
			continue
		}
		if i == 1 {
			c.url, c.alt = c.alt, c.url
			c.report(4, "Переключился на доступный сервер.")
		}
		return out, nil
	}
	return out, errors.New("Нет связи с Octagon. Повтор через 10 секунд.")
}
func (c *Client) key() string { return hash(hash(c.token) + ":" + c.match.ID) }
func (c *Client) arm() error {
	if c.mode != "mod" {
		return nil
	}
	active := filepath.Join(c.path, "active.txt")
	if c.match == nil || c.match.ModPolicy == "" || time.Now().After(c.match.Cutoff) {
		os.Remove(active)
		return nil
	}
	lines := fmt.Sprintf("%d %s\n", time.Now().Unix(), c.key())
	for _, s := range c.match.Scenarios {
		if workshop.MatchString(s.ScenarioId) {
			lines += fmt.Sprintf("%s %d %d\n", s.ScenarioId, s.Slot, s.Revision)
		}
	}
	if e := atomic(active, lines); e != nil {
		return e
	}
	return atomic(filepath.Join(c.path, "status.txt"), fmt.Sprintf("%d %s", time.Now().Unix(), c.hud))
}
func (c *Client) manifest() error {
	r, e := c.call(Body{"action": "manifest", "mod": c.mode == "mod", "historyBoards": []string{"Normal", "Ranked"}})
	if e != nil {
		return e
	}
	if r.Profile.Nickname == "" {
		return errors.New("Нет профиля в ответе.")
	}
	first := c.match == nil || r.Match == nil || c.match.ID != r.Match.ID
	c.match = r.Match
	c.targets = r.Targets
	c.next = time.Now().Add(45 * time.Second)
	for i := 1; i <= 3; i++ {
		c.report(i, fmt.Sprintf("0%d    —", i))
	}
	if c.mode == "mod" {
		raw, _ := json.Marshal(c.match)
		if e = atomic(filepath.Join(c.path, hash(c.token)+".card"), string(raw)); e != nil {
			return e
		}
	}
	if c.match == nil {
		c.report(0, r.Profile.Nickname+"   /   Нет открытого боя")
		c.report(4, "Жду публикации следующего боя.")
		return c.arm()
	}
	c.report(0, fmt.Sprintf("%s    /    W%d    ·    до %s", r.Profile.Nickname, c.match.Week, c.match.Cutoff.Local().Format("02.01 15:04")))
	for _, s := range c.match.Scenarios {
		if s.Slot >= 1 && s.Slot <= 3 {
			score := "—"
			if s.Score != nil {
				score = *s.Score
			}
			c.report(s.Slot, fmt.Sprintf("0%d    %s    ·    %s", s.Slot, score, s.Name))
		}
	}
	if c.mode == "mod" && c.match.ModPolicy == "" {
		c.report(4, "Сервер ещё не поддерживает мод. Выбери Statistics.")
		return c.arm()
	}
	if first || c.hud == "RETRY" {
		c.hud = "READY"
		msg := "Слежу за файлами истории текущего боя."
		if c.mode == "mod" {
			msg = "Жду завершения таска. Результаты идут на проверку."
			if c.match.ModPolicy == "COUNTED" {
				msg = "Жду завершения таска. Автозачёт включён."
			}
		}
		if len(c.match.Scenarios) == 0 {
			msg = "Пока нет выбранных тасков."
		}
		c.report(4, msg)
	}
	return c.arm()
}

var day = regexp.MustCompile("^[0-9]{1,2}/[0-9]{1,2}/[0-9]{4}$")

func validHistory(raw []byte) bool {
	var d map[string][]any
	if json.Unmarshal(raw, &d) != nil || len(d) != 10 {
		return false
	}
	n := len(d["Score"])
	if n == 0 || n > 20000 {
		return false
	}
	for _, k := range strings.Fields("Date Score ExtraScore Accuracy CriticalRate Damage Kills TTK TBK DistanceTraveled") {
		if len(d[k]) != n {
			return false
		}
		for _, v := range d[k] {
			if k == "Date" {
				s, ok := v.(string)
				if !ok || !day.MatchString(s) {
					return false
				}
			} else if _, ok := v.(float64); !ok {
				return false
			}
		}
	}
	return true
}
func (c *Client) history() error {
	for _, t := range c.targets {
		if (t.Board != "Normal" && t.Board != "Ranked") || !filepath.IsLocal(t.Filename) || strings.ContainsAny(t.Filename, "/\\:") || !strings.HasSuffix(t.Filename, ".json") {
			continue
		}
		folder := filepath.Join(c.path, t.Board)
		p := filepath.Join(folder, t.Filename)
		if st, e := os.Lstat(folder); e != nil || !st.IsDir() {
			continue
		}
		st, e := os.Lstat(p)
		if e != nil || !st.Mode().IsRegular() {
			continue
		}
		k := fmt.Sprint(c.match.ID, "/", t.Slot, "/", t.Revision, "/", p)
		sig := fmt.Sprint(st.ModTime().UnixNano(), "/", st.Size())
		if c.seen[k] == sig {
			continue
		}
		if st.Size() > 131072 {
			c.report(4, t.Filename+" больше 128 КиБ. Отправь скриншот.")
			c.seen[k] = sig
			continue
		}
		data, e := os.ReadFile(p)
		if e != nil {
			continue
		}
		data = bytes.TrimPrefix(data, []byte{239, 187, 191})
		if !validHistory(data) {
			c.report(4, "Не удалось прочитать историю "+t.Filename)
			continue
		}
		r, e := c.call(Body{"action": "observe", "matchId": c.match.ID, "slot": t.Slot, "revision": t.Revision, "board": t.Board, "filename": t.Filename, "raw": string(data)})
		if e != nil {
			if e == httpCode(409) || e == httpCode(422) {
				c.seen[k] = sig
			}
			return e
		}
		if e = c.result(r, t.Slot); e != nil {
			return e
		}
		c.seen[k] = sig
		break
	}
	return nil
}
func (c *Client) result(r Reply, slot int) error {
	label := map[string]string{"COUNTED": "Засчитано", "PENDING": "На проверке", "ACCEPTED": "Подтверждено", "REJECTED": "Отклонено", "VOID": "Снято", "OBSERVED": "Получено без зачёта", "BASELINE": "Нет подходящих дат", "UNCHANGED": "Нет новых результатов"}[r.State]
	if label == "" {
		return errors.New("Неизвестный ответ сервера.")
	}
	c.hud = r.State + " " + r.Score
	c.report(4, fmt.Sprintf("Таск %d   /   %s   %s", slot, label, r.Score))
	if r.State == "COUNTED" && time.Until(c.next) > 10*time.Second {
		c.next = time.Now().Add(10 * time.Second)
	}
	return c.arm()
}
func (c *Client) modRun() error {
	base := filepath.Join(c.path, c.key())
	name := base + ".runs"
	if !file(name) {
		return nil
	}
	f, e := os.Open(name)
	if e != nil {
		return e
	}
	defer f.Close()
	pos, _ := os.ReadFile(base + ".pos")
	off, _ := strconv.ParseInt(string(pos), 10, 64)
	if _, e = f.Seek(off, 0); e != nil {
		return e
	}
	line, e := bufio.NewReaderSize(f, 2048).ReadSlice('\n')
	if e == io.EOF {
		return nil
	}
	if e != nil {
		return e
	}
	ack := func() error { return atomic(base+".pos", fmt.Sprint(off+int64(len(line)))) }
	a := strings.SplitN(strings.TrimRight(string(line), "\r\n"), "\t", 9)
	if len(a) != 9 {
		return ack()
	}
	end, _ := strconv.ParseInt(a[0], 10, 64)
	slot, _ := strconv.Atoi(a[3])
	rev, _ := strconv.Atoi(a[4])
	sec, _ := strconv.Atoi(a[7])
	for _, t := range c.match.Scenarios {
		if t.ScenarioId != a[2] || t.Slot != slot || t.Revision != rev {
			continue
		}
		key := base + "/" + a[2] + "/" + a[4]
		value, e := strconv.ParseFloat(a[6], 64)
		if e != nil || value <= 0 {
			return ack()
		}
		if c.match.ModPolicy == "PENDING" {
			old, _ := strconv.ParseFloat(c.seen[key], 64)
			if t.Score != nil {
				v, _ := strconv.ParseFloat(*t.Score, 64)
				old = max(old, v)
			}
			if value <= old {
				return ack()
			}
		}
		r, e := c.call(Body{"action": "modRun", "matchId": c.match.ID, "slot": slot, "revision": rev, "scenarioId": a[2], "playMode": a[5], "score": a[6], "seconds": sec, "endedAt": end, "name": a[8], "runId": hash(filepath.Base(name) + string(line))})
		if e == httpCode(409) || e == httpCode(422) {
			if err := ack(); err != nil {
				return err
			}
			return e
		}
		if e != nil {
			return e
		}
		if e = c.result(r, slot); e != nil {
			return e
		}
		if r.State == "PENDING" || r.State == "COUNTED" {
			c.seen[key] = a[6]
		}
		return ack()
	}
	return ack()
}
func (c *Client) run() {
	if c.mode == "mod" {
		defer func() {
			os.Remove(filepath.Join(c.path, "active.txt"))
			atomic(filepath.Join(c.path, "status.txt"), fmt.Sprintf("%d OFFLINE", time.Now().Unix()))
		}()
		if raw, e := os.ReadFile(filepath.Join(c.path, hash(c.token)+".card")); e == nil {
			json.Unmarshal(raw, &c.match)
			c.hud = "RETRY"
			c.arm()
		}
	}
	var retry time.Time
	for c.ctx.Err() == nil {
		now := time.Now()
		if now.After(c.beat) {
			c.arm()
			c.beat = now.Add(15 * time.Second)
		}
		if now.After(retry) {
			var e error
			if now.After(c.next) {
				e = c.manifest()
			}
			if e == nil && c.match != nil && now.Before(c.match.Cutoff) {
				if c.mode == "history" {
					e = c.history()
				} else if c.match.ModPolicy != "" {
					e = c.modRun()
				}
			}
			if e != nil {
				c.report(4, e.Error())
				if e == httpCode(401) {
					return
				}
				c.hud = "RETRY"
				retry = now.Add(10 * time.Second)
				if e == httpCode(429) {
					retry = now.Add(65 * time.Second)
				}
			}
		}
		select {
		case <-c.ctx.Done():
			return
		case <-time.After(2 * time.Second):
		}
	}
}
