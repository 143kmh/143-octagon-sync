package main

import (
	"context"
	"os"
	"path/filepath"
	"regexp"
	"runtime"
	"strings"
	"syscall"
	"unsafe"
)

var u = syscall.NewLazyDLL("user32.dll")
var g = syscall.NewLazyDLL("gdi32.dll")
var shell = syscall.NewLazyDLL("shell32.dll")
var ole = syscall.NewLazyDLL("ole32.dll")

func w(s string) *uint16 { return syscall.StringToUTF16Ptr(strings.ReplaceAll(s, "\x00", "")) }

//go:uintptrescapes
func call(s string, a ...uintptr) uintptr { v, _, _ := u.NewProc(s).Call(a...); return v }

var backup, updates, remove, hwnd, inst, token, path, pick, connect, brush, title uintptr
var rows [5]uintptr
var saveToken, forgetToken uintptr

type event struct {
	i int
	s string
}

var events = make(chan event, 64)
var cancel context.CancelFunc

func set(h uintptr, s string) {
	p := w(s)
	call("SetWindowTextW", h, uintptr(unsafe.Pointer(p)))
	runtime.KeepAlive(p)
}
func get(h uintptr) string {
	var b [2048]uint16
	call("GetWindowTextW", h, uintptr(unsafe.Pointer(&b[0])), 2048)
	return strings.TrimSpace(syscall.UTF16ToString(b[:]))
}
func auto() string {
	root := filepath.Join(os.Getenv("ProgramFiles(x86)"), "Steam")
	roots := []string{root}
	data, _ := os.ReadFile(filepath.Join(root, "steamapps", "libraryfolders.vdf"))
	for _, m := range regexp.MustCompile(`"path"\s+"([^"]+)"`).FindAllSubmatch(data, -1) {
		roots = append(roots, strings.ReplaceAll(string(m[1]), `\\`, `\`))
	}
	for _, r := range roots {
		if mode, p := resolve(filepath.Join(r, "steamapps", "common", "Aimbeast")); mode == "history" {
			return p
		}
	}
	return ""
}
func browse() {
	var b [260]uint16
	info := struct {
		owner, root    uintptr
		display, label *uint16
		flags          uint32
		cb, arg        uintptr
		img            int32
	}{owner: hwnd, display: &b[0], label: w("Aimbeast / Statistics или ue4ss отдельной копии"), flags: 0x41}
	id, _, _ := shell.NewProc("SHBrowseForFolderW").Call(uintptr(unsafe.Pointer(&info)))
	runtime.KeepAlive(info)
	if id != 0 {
		defer ole.NewProc("CoTaskMemFree").Call(id)
		ok, _, _ := shell.NewProc("SHGetPathFromIDListW").Call(id, uintptr(unsafe.Pointer(&b[0])))
		if ok != 0 {
			set(path, syscall.UTF16ToString(b[:]))
		}
	}
}
func toggle() {
	if cancel != nil {
		cancel()
		set(rows[4], "Остановлено")
		return
	}
	t := get(token)
	if !tokenPattern.MatchString(t) {
		set(rows[4], "Вставь токен Octagon Sync из раздела «Мой бой».")
		return
	}
	m, p := resolve(get(path))
	if m == "" {
		set(rows[4], "Укажи папку Aimbeast с историей или папку ue4ss.")
		return
	}
	if m == "install" {
		msg := w("Установить Octagon Lite в Mods? Только для отдельной копии Play Offline с UE4SS. Перед установкой закрой игру.")
		caption := w("143 OCTAGON")
		yes := call("MessageBoxW", hwnd, uintptr(unsafe.Pointer(msg)), uintptr(unsafe.Pointer(caption)), 0x124)
		runtime.KeepAlive(msg)
		runtime.KeepAlive(caption)
		if yes != 6 {
			return
		}
		var e error
		p, e = install(p)
		if e != nil {
			set(rows[4], e.Error())
			return
		}
		m = "mod"
	}
	ctx, stop := context.WithCancel(context.Background())
	cancel = stop
	for _, h := range []uintptr{token, path, pick, backup, remove, saveToken, forgetToken} {
		call("EnableWindow", h, 0)
	}
	set(connect, "Остановить")
	set(rows[0], "Подключение…")
	for i := 1; i < 5; i++ {
		set(rows[i], "")
	}
	c := Client{ctx: ctx, token: t, path: p, mode: m, url: api, seen: map[string]string{}, report: func(i int, s string) { events <- event{i, s}; call("PostMessageW", hwnd, 0x8001, 0, 0) }}
	if call("SendMessageW", backup, 240, 0, 0) == 1 {
		c.url, c.alt = secondary, api
	}
	go func() { c.run(); c.report(5, "") }()
}
func prompt(s string) bool {
	return call("MessageBoxW", hwnd, uintptr(unsafe.Pointer(w(s))), uintptr(unsafe.Pointer(w("Octagon Lite"))), 0x124) == 6
}
func proc(h, msg, a, b uintptr) uintptr {
	switch msg {
	case 2:
		if cancel != nil {
			cancel()
		}
		call("PostQuitMessage", 0)
		return 0
	case 273:
		if a == 107 && cancel == nil {
			saveCurrentToken()
		} else if a == 108 && cancel == nil {
			forgetCurrentToken()
		} else if a == 106 {
			showStartup(true)
		} else if a == 103 {
			call("EnableWindow", updates, 0)
			go func() {
				tag, err := checkUpdate()
				if err != nil {
					tag = "error"
				}
				events <- event{6, tag}
				call("PostMessageW", hwnd, 0x8001, 0, 0)
			}()
		} else if a == 104 && cancel == nil {
			if prompt("Закрой игру. Удалить мод Lite и его локальные журналы из выбранной папки? История Aimbeast останется.") {
				if err := removeMod(get(path)); err != nil {
					set(rows[4], err.Error())
				} else {
					set(rows[4], "Мод удалён. Чтобы удалить клиент, закрой окно и удали EXE.")
				}
			}
		} else if a == 1 {
			toggle()
		} else if a == 102 {
			browse()
		}
		return 0
	case 0x8001:
		var e event
		select {
		case e = <-events:
		default:
			return 0
		}
		if e.i == 6 {
			call("EnableWindow", updates, 1)
			if e.s == "error" {
				set(rows[4], "Не удалось проверить релизы GitHub.")
			} else if e.s == "" {
				set(rows[4], "Более свежего релиза Lite на GitHub не найдено.")
			} else if prompt("Доступна " + e.s + ". Открыть GitHub? Скачай Octagon-Lite.exe, закрой клиент и замени старый файл.") {
				shell.NewProc("ShellExecuteW").Call(hwnd, uintptr(unsafe.Pointer(w("open"))), uintptr(unsafe.Pointer(w(releases+"/tag/"+e.s))), 0, 0, 1)
			}
		} else if e.i == 5 {
			cancel()
			cancel = nil
			for _, k := range []uintptr{token, path, pick, backup, remove, saveToken, forgetToken} {
				call("EnableWindow", k, 1)
			}
			set(connect, "Подключить")
		} else {
			set(rows[e.i], e.s)
		}
		return 0
	case 0x138:
		color := uintptr(0xede9e7)
		if b == title || b == rows[4] {
			color = 0x65ceff
		}
		g.NewProc("SetTextColor").Call(a, color)
		g.NewProc("SetBkColor").Call(a, 0x201a18)
		return brush
	}
	return call("DefWindowProcW", h, msg, a, b)
}
func main() {
	runtime.LockOSThread()
	ole.NewProc("OleInitialize").Call(0)
	inst, _, _ = syscall.NewLazyDLL("kernel32.dll").NewProc("GetModuleHandleW").Call(0)
	brush, _, _ = g.NewProc("CreateSolidBrush").Call(0x201a18)
	cl := struct {
		style                      uint32
		fn                         uintptr
		x, y                       int32
		instance, icon, cursor, bg uintptr
		menu, name                 *uint16
	}{fn: syscall.NewCallback(proc), instance: inst, cursor: call("LoadCursorW", 0, 32512), bg: brush, name: w("OctagonLite051")}
	if call("RegisterClassW", uintptr(unsafe.Pointer(&cl))) == 0 {
		return
	}
	create := func(kind, s string, style, x, y, width, height, id, ex uintptr) uintptr {
		k, v := w(kind), w(s)
		h := call("CreateWindowExW", ex, uintptr(unsafe.Pointer(k)), uintptr(unsafe.Pointer(v)), style, x, y, width, height, hwnd, id, inst, 0)
		runtime.KeepAlive(k)
		runtime.KeepAlive(v)
		return h
	}
	hwnd = create("OctagonLite051", "143  /  Octagon Lite   0.5.1 (QA)", 0xca0000, 0x80000000, 0x80000000, 600, 688, 0, 0)
	if hwnd == 0 {
		return
	}
	font := func(size, weight uintptr) uintptr {
		name := w("Segoe UI")
		f, _, _ := g.NewProc("CreateFontW").Call(0-size, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, uintptr(unsafe.Pointer(name)))
		runtime.KeepAlive(name)
		return f
	}
	normal := font(16, 400)
	add := func(k, s string, x, y, width, height, id, flags uintptr) uintptr {
		ex := uintptr(0)
		if k == "EDIT" {
			ex = 512
		}
		h := create(k, s, 0x50000000|flags, x, y, width, height, id, ex)
		call("SendMessageW", h, 48, normal, 1)
		return h
	}
	label := func(s string, y uintptr) uintptr { return add("STATIC", s, 24, y, 532, 26, 0, 0x4080) }
	title = label("143    /    OCTAGON LITE", 18)
	call("SendMessageW", title, 48, font(23, 700), 1)
	label("Папка Aimbeast   /   для офлайн-мода выбери ue4ss", 62)
	path = add("EDIT", auto(), 24, 88, 418, 30, 0, 0x10080)
	pick = add("BUTTON", "Обзор…", 450, 87, 106, 32, 102, 65536)
	label("Токен Octagon Sync   /   Мой бой", 134)
	token = add("EDIT", "", 24, 160, 532, 30, 0, 0x100a0)
	label("На 143aim.club уйдут истории тасков боя или скоры мода.", 200)
	connect = add("BUTTON", "Подключить", 24, 234, 158, 38, 1, 65536)
	rows[0] = add("STATIC", "Нет подключения", 198, 242, 360, 25, 0, 0x4080)
	for i := 1; i <= 3; i++ {
		rows[i] = label("—", uintptr(262+i*32))
	}
	rows[4] = add("STATIC", "Оставь это окно открытым во время игры.", 24, 399, 530, 58, 0, 128)

	backup = add("BUTTON", "Сначала sync.143aim.club, затем основной сайт", 24, 457, 532, 30, 105, 0x10003)
	updates = add("BUTTON", "Проверить обновления", 24, 500, 253, 34, 103, 65536)
	remove = add("BUTTON", "Удалить офлайн-мод", 292, 500, 264, 34, 104, 65536)
	startup = add("BUTTON", "Автозапуск при входе в Windows", 24, 544, 532, 30, 106, 0x10003)
	saveToken = add("BUTTON", "Сохранить токен в Windows", 24, 580, 253, 34, 107, 65536)
	forgetToken = add("BUTTON", "Забыть токен", 292, 580, 264, 34, 108, 65536)
	showStartup(false)
	restoreSavedToken()
	call("ShowWindow", hwnd, 1)
	call("SetFocus", token)
	var message [8]uintptr
	for int32(call("GetMessageW", uintptr(unsafe.Pointer(&message)), 0, 0, 0)) > 0 {
		if call("IsDialogMessageW", hwnd, uintptr(unsafe.Pointer(&message))) == 0 {
			call("TranslateMessage", uintptr(unsafe.Pointer(&message)))
			call("DispatchMessageW", uintptr(unsafe.Pointer(&message)))
		}
	}
}
