package main

import (
	"fmt"
	"os"
	"testing"
	"time"
)

func TestCredentialManagerLifecycle(t *testing.T) {
	target := fmt.Sprintf("%s/test-%d-%d", credentialTarget, os.Getpid(), time.Now().UnixNano())
	t.Cleanup(func() {
		if err := forgetCredential(target); err != nil {
			t.Error(err)
		}
	})
	first := "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
	second := "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210"
	for _, token := range []string{first, second} {
		if err := writeCredential(target, token); err != nil {
			t.Fatal(err)
		}
		if got, err := readCredential(target); err != nil || got != token {
			t.Fatalf("credential roundtrip failed: %v", err)
		}
	}
	if err := forgetCredential(target); err != nil {
		t.Fatal(err)
	}
	if got, err := readCredential(target); err != nil || got != "" {
		t.Fatalf("credential wasn't cleared: %v", err)
	}
}
