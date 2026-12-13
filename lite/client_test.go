package main

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
	_ "time/tzdata"
)

func TestBridge(t *testing.T) {
	if os.Getenv("TEST_URL") == "" {
		t.Skip()
	}
	root := t.TempDir()
	c := Client{ctx: context.Background(), token: os.Getenv("TEST_TOKEN"), url: os.Getenv("TEST_URL"), path: root, mode: "history", seen: map[string]string{}, report: func(i int, s string) { t.Log(i, s) }}
	check := func(e error) {
		if e != nil {
			t.Fatal(e)
		}
	}
	check(c.manifest())
	t.Log(c.targets)
	loc, _ := time.LoadLocation("Europe/Kyiv")
	d := Body{"Date": []string{"19/10/2020", time.Now().In(loc).Format("02/01/2006")}, "Score": []int{1100, 980}}
	for _, k := range strings.Fields("ExtraScore Accuracy CriticalRate Damage Kills TTK TBK DistanceTraveled") {
		d[k] = []int{0, 0}
	}
	b, _ := json.Marshal(d)
	for _, v := range c.targets {
		if v.Slot == 3 && v.Board == "Normal" {
			check(os.Mkdir(filepath.Join(root, v.Board), 0700))
			check(os.WriteFile(filepath.Join(root, v.Board, v.Filename), b, 0600))
			break
		}
	}
	check(c.history())
	if !strings.HasPrefix(c.hud, "COUNTED 980") {
		t.Error(c.hud)
	}
	check(os.Mkdir(filepath.Join(root, "Mods"), 0700))
	p, e := install(root)
	check(e)
	c.mode = "mod"
	c.path = p
	check(c.manifest())
	check(os.WriteFile(filepath.Join(p, c.key()+".runs"), []byte(fmt.Sprintf("%d\t1\t3043777941\t3\t1\tnormal\t990\t60\tOOT switch\n", time.Now().Unix()-1)), 0600))
	check(c.modRun())
	if !strings.HasPrefix(c.hud, "COUNTED 990") {
		t.Error(c.hud)
	}
}
