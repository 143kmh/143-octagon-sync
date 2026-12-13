package main

import (
	"errors"
	"runtime"
	"syscall"
	"unsafe"
)

const credentialTarget = "143 Aim Club/Octagon Lite"
const genericCredential = 1
const localMachinePersistence = 2
const maxCredentialBlob = 2560

var credentialNotFound = syscall.Errno(1168)

type winCredential struct {
	flags, kind        uint32
	target, comment    *uint16
	written            syscall.Filetime
	size               uint32
	blob               *byte
	persistence, count uint32
	attributes         uintptr
	alias, user        *uint16
}

func readCredential(target string) (string, error) {
	name := w(target)
	var c *winCredential
	ok, _, err := adv.NewProc("CredReadW").Call(uintptr(unsafe.Pointer(name)), genericCredential, 0, uintptr(unsafe.Pointer(&c)))
	runtime.KeepAlive(name)
	if ok == 0 {
		if errors.Is(err, credentialNotFound) {
			return "", nil
		}
		return "", err
	}
	defer adv.NewProc("CredFree").Call(uintptr(unsafe.Pointer(c)))
	if c.blob == nil || c.size == 0 || c.size > maxCredentialBlob {
		return "", errors.New("invalid credential")
	}
	blob := unsafe.Slice(c.blob, c.size)
	t := string(blob)
	clear(blob)
	if !tokenPattern.MatchString(t) {
		return "", errors.New("invalid credential")
	}
	return t, nil
}

func writeCredential(target, t string) error {
	if !tokenPattern.MatchString(t) || len(t) > maxCredentialBlob {
		return errors.New("invalid token")
	}
	blob := []byte(t)
	defer clear(blob)
	c := winCredential{kind: genericCredential, target: w(target), user: w("Octagon Lite"), size: uint32(len(blob)), blob: &blob[0], persistence: localMachinePersistence}
	ok, _, err := adv.NewProc("CredWriteW").Call(uintptr(unsafe.Pointer(&c)), 0)
	runtime.KeepAlive(c)
	runtime.KeepAlive(blob)
	if ok == 0 {
		return err
	}
	return nil
}

func forgetCredential(target string) error {
	name := w(target)
	ok, _, err := adv.NewProc("CredDeleteW").Call(uintptr(unsafe.Pointer(name)), genericCredential, 0)
	runtime.KeepAlive(name)
	if ok == 0 && !errors.Is(err, credentialNotFound) {
		return err
	}
	return nil
}

func restoreSavedToken() {
	t, err := readCredential(credentialTarget)
	if err != nil {
		set(rows[4], "Не удалось открыть Диспетчер учётных данных Windows. Можно ввести токен вручную.")
	} else if t != "" {
		set(token, t)
		set(rows[4], "Токен восстановлен из Windows. Проверь папку и нажми «Подключить».")
	}
}

func saveCurrentToken() {
	if !tokenPattern.MatchString(get(token)) {
		set(rows[4], "Сначала введи действующий токен Octagon Sync.")
		return
	}
	if err := writeCredential(credentialTarget, get(token)); err != nil {
		set(rows[4], "Windows не сохранила токен. Подключение без сохранения доступно.")
		return
	}
	set(rows[4], "Токен сохранён в Диспетчере учётных данных Windows.")
}

func forgetCurrentToken() {
	if err := forgetCredential(credentialTarget); err != nil {
		set(rows[4], "Не удалось удалить сохранённый токен. Проверь Диспетчер учётных данных Windows.")
		return
	}
	set(token, "")
	set(rows[4], "Токен удалён с этого ПК. Чтобы отозвать его на сервере, открой «Мой бой».")
}
