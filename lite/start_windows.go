package main

import (
	"os"
	"strings"
	"syscall"
	"unsafe"
)

var startup uintptr

const runKey = `Software\Microsoft\Windows\CurrentVersion\Run`
const runName = "143 Octagon Lite"

var adv = syscall.NewLazyDLL("advapi32.dll")

func startupValue(change *bool) (string, error) {
	var key syscall.Handle
	access := uint32(syscall.KEY_QUERY_VALUE)
	if change != nil {
		access |= syscall.KEY_SET_VALUE
	}
	err := syscall.RegOpenKeyEx(syscall.HKEY_CURRENT_USER, w(runKey), 0, access, &key)
	if err == syscall.ERROR_FILE_NOT_FOUND {
		if change == nil || !*change {
			return "", nil
		}
		code, _, _ := adv.NewProc("RegCreateKeyExW").Call(syscall.HKEY_CURRENT_USER, uintptr(unsafe.Pointer(w(runKey))), 0, 0, 0, uintptr(access), 0, uintptr(unsafe.Pointer(&key)), 0)
		if code != 0 {
			return "", syscall.Errno(code)
		}
	} else if err != nil {
		return "", err
	}
	defer syscall.RegCloseKey(key)
	name := w(runName)
	if change != nil {
		var code uintptr
		if *change {
			exe, e := os.Executable()
			if e != nil {
				return "", e
			}
			data, e := syscall.UTF16FromString(`"` + exe + `"`)
			if e != nil || len(data) > 260 {
				return "", syscall.Errno(87)
			}
			code, _, _ = adv.NewProc("RegSetValueExW").Call(uintptr(key), uintptr(unsafe.Pointer(name)), 0, syscall.REG_SZ, uintptr(unsafe.Pointer(&data[0])), uintptr(2*len(data)))
		} else {
			code, _, _ = adv.NewProc("RegDeleteValueW").Call(uintptr(key), uintptr(unsafe.Pointer(name)))
			if code == 2 {
				code = 0
			}
		}
		if code != 0 {
			return "", syscall.Errno(code)
		}
	}
	var data [512]uint16
	var kind uint32
	size := uint32(2 * len(data))
	err = syscall.RegQueryValueEx(key, name, nil, &kind, (*byte)(unsafe.Pointer(&data[0])), &size)
	if err == syscall.ERROR_FILE_NOT_FOUND {
		return "", nil
	}
	if err != nil {
		return "", err
	}
	if kind != syscall.REG_SZ {
		return "", syscall.Errno(13)
	}
	return syscall.UTF16ToString(data[:]), nil
}
func showStartup(clicked bool) {
	var change *bool
	wanted := call("SendMessageW", startup, 240, 0, 0) == 1
	if clicked {
		change = &wanted
	}
	value, err := startupValue(change)
	failed := err != nil
	if failed {
		value, err = startupValue(nil)
	}
	checked := uintptr(0)
	if value != "" {
		checked = 1
	}
	call("SendMessageW", startup, 241, checked, 0)
	exe, _ := os.Executable()
	hint := ""
	switch {
	case err != nil:
		call("EnableWindow", startup, 0)
		hint = "Windows не дала прочитать настройку автозапуска."
	case failed || clicked && wanted != (checked == 1):
		hint = "Не удалось изменить автозапуск. Проверь права и длину пути."
	case checked == 1 && !strings.EqualFold(value, `"`+exe+`"`):
		hint = "В автозапуске другая копия Lite. Выключи и включи заново для этой версии."
	case clicked && wanted:
		hint = "При входе в Windows откроется Lite. Сохранённый токен подставится. Подключение вручную."
	case clicked:
		hint = "Автозапуск отключён."
	}
	if hint != "" {
		set(rows[4], hint)
	}
}
