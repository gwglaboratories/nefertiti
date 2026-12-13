package repository

import (
	"os"
	"path/filepath"
	"testing"
)

func TestMemoryRepositoryIsolationAndPurgeOnClose(t *testing.T) {
	repo := NewMemoryRepository()
	if err := repo.Init(); err != nil {
		t.Fatalf("Init failed: %v", err)
	}

	if err := repo.SaveMessage("ctx-1", "t-1", "user", "hello from ctx-1"); err != nil {
		t.Fatalf("SaveMessage failed: %v", err)
	}
	if err := repo.SaveMessage("ctx-2", "t-2", "user", "hello from ctx-2"); err != nil {
		t.Fatalf("SaveMessage failed: %v", err)
	}

	h1, err := repo.GetHistory("ctx-1")
	if err != nil {
		t.Fatalf("GetHistory failed: %v", err)
	}
	if len(h1) != 1 || h1[0].Content != "hello from ctx-1" {
		t.Fatalf("unexpected ctx-1 history: %+v", h1)
	}

	h2, err := repo.GetHistory("ctx-2")
	if err != nil {
		t.Fatalf("GetHistory failed: %v", err)
	}
	if len(h2) != 1 || h2[0].Content != "hello from ctx-2" {
		t.Fatalf("unexpected ctx-2 history: %+v", h2)
	}

	if err := repo.Close(); err != nil {
		t.Fatalf("Close failed: %v", err)
	}

	after, err := repo.GetHistory("ctx-1")
	if err != nil {
		t.Fatalf("GetHistory after Close failed: %v", err)
	}
	if len(after) != 0 {
		t.Fatalf("expected 0 messages after Close, got %d", len(after))
	}
}

func TestValidateSQLCipherKeyFailsClosed(t *testing.T) {
	badKeys := []string{
		"",
		"   ",
		"short-key",
		"change-me-in-production",
		"change-me-sqlcipher-key",
		"your-sqlcipher-encryption-key-here",
	}
	for _, k := range badKeys {
		if _, err := ValidateSQLCipherKey(k); err == nil {
			t.Fatalf("expected error for weak/placeholder key %q, got nil", k)
		}
	}

	valid := "a-strong-unique-sqlcipher-key-2026!"
	got, err := ValidateSQLCipherKey(valid)
	if err != nil {
		t.Fatalf("expected valid key to pass, got error: %v", err)
	}
	if got != valid {
		t.Fatalf("expected %q, got %q", valid, got)
	}

	// Ensure NewSQLiteRepository fails closed without creating a DB when SQLCIPHER_KEY is missing
	prev, hadPrev := os.LookupEnv("SQLCIPHER_KEY")
	_ = os.Unsetenv("SQLCIPHER_KEY")
	defer func() {
		if hadPrev {
			_ = os.Setenv("SQLCIPHER_KEY", prev)
		} else {
			_ = os.Unsetenv("SQLCIPHER_KEY")
		}
	}()

	dbPath := filepath.Join(t.TempDir(), "should_not_open.db")
	if _, err := NewSQLiteRepository(dbPath); err == nil {
		t.Fatalf("expected NewSQLiteRepository to fail closed when SQLCIPHER_KEY is unset")
	}
}
