package main

import (
	"context"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestUpdates(t *testing.T) {
	tag, e := latest(strings.NewReader(`[{"tag_name":"lite-v0.5.0","assets":[{"name":"Octagon-Lite.exe"}]},{"tag_name":"lite-v0.6.0","assets":[{"name":"Octagon-Lite.exe"}]},{"tag_name":"lite-v0.7.0","prerelease":true,"assets":[{"name":"Octagon-Lite.exe"}]},{"tag_name":"v2.0.0","assets":[{"name":"Octagon-Lite.exe"}]}]`))
	if e != nil || tag != "lite-v0.6.0" {
		t.Fatal(tag, e)
	}
}
func TestRemoval(t *testing.T) {
	r := t.TempDir()
	os.Mkdir(filepath.Join(r, "Mods"), 0700)
	os.WriteFile(filepath.Join(r, "Mods", "mods.txt"), nil, 0600)
	p, e := install(r)
	if e != nil {
		t.Fatal(e)
	}
	base := filepath.Join(p, hash("example"))
	os.WriteFile(base+".runs", []byte("pending"), 0600)
	os.WriteFile(filepath.Join(p, "other.txt"), nil, 0600)
	if removeMod(r) == nil || !file(base+".runs") {
		t.Fatal("lost queue")
	}
	os.WriteFile(base+".pos", []byte("7"), 0600)
	if e = removeMod(r); e != nil || file(base+".runs") || !file(filepath.Join(p, "other.txt")) || file(filepath.Join(p, "Scripts", "main.lua")) {
		t.Fatal("cleanup", e)
	}
}
func TestFailover(t *testing.T) {
	for _, status := range []int{403, 502, 401, 429} {
		first := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { w.WriteHeader(status) }))
		defer first.Close()
		next := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { w.Write([]byte(`{"state":"COUNTED"}`)) }))
		defer next.Close()
		c := Client{url: first.URL, alt: next.URL, ctx: context.Background(), report: func(int, string) {}}
		r, e := c.call(Body{"action": "manifest"})
		if status == 403 || status == 502 {
			if e != nil || r.State != "COUNTED" || c.url != next.URL {
				t.Fatal(status, e)
			}
		} else if e != httpCode(status) || c.url != first.URL {
			t.Fatal(status, e)
		}
	}
}
