package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
)

const releases = "https://github.com/143kmh/143-octagon-sync/releases"

var version = regexp.MustCompile(`^lite-v([0-9]{1,4})\.([0-9]{1,4})\.([0-9]{1,4})$`)

func latest(reader io.Reader) (string, error) {
	var list []struct {
		Tag               string `json:"tag_name"`
		Draft, Prerelease bool
		Assets            []struct{ Name string }
	}
	if err := json.NewDecoder(reader).Decode(&list); err != nil {
		return "", err
	}
	best := 50001
	tag := ""
	for _, r := range list {
		m := version.FindStringSubmatch(r.Tag)
		if m == nil || r.Draft || r.Prerelease {
			continue
		}
		v := 0
		for _, s := range m[1:] {
			n, _ := strconv.Atoi(s)
			v = v*10000 + n
		}
		for _, a := range r.Assets {
			if a.Name == "Octagon-Lite.exe" && v > best {
				best = v
				tag = r.Tag
			}
		}
	}
	return tag, nil
}
func checkUpdate() (string, error) {
	r, e := web.Get("https://api.github.com/repos/143kmh/143-octagon-sync/releases?per_page=30")
	if e != nil {
		return "", e
	}
	defer r.Body.Close()
	if r.StatusCode != 200 {
		return "", fmt.Errorf("GitHub HTTP %d", r.StatusCode)
	}
	return latest(io.LimitReader(r.Body, 4<<20))
}

var generated = regexp.MustCompile(`^[a-f0-9]{64}\.(card|runs|pos)$`)

func removeMod(root string) error {
	bad := errors.New("Выбери папку ue4ss с неизменённым модом Lite 0.3–0.5.")
	m, p := resolve(root)
	if m == "install" {
		p = filepath.Join(p, "Mods", "OctagonLite")
	} else if m != "mod" {
		return bad
	}
	p, e := filepath.EvalSymlinks(p)
	if e != nil || strings.Contains(strings.ToLower(filepath.ToSlash(p)), "/steamapps/") || !strings.EqualFold(filepath.Base(p), "OctagonLite") || !strings.EqualFold(filepath.Base(filepath.Dir(p)), "Mods") {
		return bad
	}
	scripts := filepath.Join(p, "Scripts")
	if st, err := os.Lstat(scripts); err != nil || !st.IsDir() {
		return bad
	}
	main := filepath.Join(scripts, "main.lua")
	raw, e := os.ReadFile(main)
	if e != nil || !file(main) || string(raw) != strings.ReplaceAll(lua, "__OCTAGON_DIR__", strconv.Quote(filepath.ToSlash(p))) {
		return bad
	}
	entries, e := os.ReadDir(p)
	if e != nil {
		return bad
	}
	files := []string{}
	for _, entry := range entries {
		n := entry.Name()
		if n == "Scripts" {
			continue
		}
		if !generated.MatchString(n) && n != "enabled.txt" && n != "active.txt" && n != "status.txt" {
			continue
		}
		f := filepath.Join(p, n)
		if !file(f) {
			return bad
		}
		if strings.HasSuffix(n, ".runs") {
			b, _ := os.ReadFile(strings.TrimSuffix(f, ".runs") + ".pos")
			pos, _ := strconv.ParseInt(string(b), 10, 64)
			st, err := entry.Info()
			if err != nil || st.Size() != pos {
				return errors.New("Есть неотправленные попытки. Очередь и мод сохранены.")
			}
		}
		files = append(files, f)
	}
	for _, f := range append([]string{main}, files...) {
		if e = os.Remove(f); e != nil {
			return e
		}
	}
	os.Remove(scripts)
	os.Remove(p)
	return nil
}
