package main

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"sync/atomic"
	"testing"
	"time"

	"agents/redundancy"
)

func TestLoadRemediationConfig_OptInDefaultAndEnvParsing(t *testing.T) {
	t.Setenv("SECURITY_AUTO_REMEDIATE", "")
	t.Setenv("SECURITY_REMEDIATE_COOLDOWN_SEC", "")
	cfg := loadRemediationConfig("https://localhost:8185")
	if cfg.AutoRemediate {
		t.Fatalf("expected SECURITY_AUTO_REMEDIATE to default to false (opt-in)")
	}
	if cfg.Cooldown != 600*time.Second {
		t.Fatalf("expected default cooldown 600s, got %v", cfg.Cooldown)
	}

	t.Setenv("SECURITY_AUTO_REMEDIATE", "true")
	t.Setenv("SECURITY_REMEDIATE_COOLDOWN_SEC", "120")
	t.Setenv("SECURITY_VAULT_PROJECT_NAME", "sec-ops")
	cfg = loadRemediationConfig("https://localhost:8185")
	if !cfg.AutoRemediate {
		t.Fatalf("expected SECURITY_AUTO_REMEDIATE=true to enable auto-remediation")
	}
	if cfg.Cooldown != 120*time.Second {
		t.Fatalf("expected cooldown 120s, got %v", cfg.Cooldown)
	}
	if cfg.VaultProjectName != "sec-ops" {
		t.Fatalf("expected VaultProjectName=sec-ops, got %q", cfg.VaultProjectName)
	}
}

func TestRemediationController_VaultPrecheckBlocksRoutaWhenVaultUnhealthy(t *testing.T) {
	var routaCalls int32
	vaultSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusServiceUnavailable)
	}))
	defer vaultSrv.Close()

	routaSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		atomic.AddInt32(&routaCalls, 1)
		w.WriteHeader(http.StatusOK)
	}))
	defer routaSrv.Close()

	secMon := redundancy.NewSecurityMonitorWatchdog(nil, nil)
	finding := secMon.RecordFinding(redundancy.SecurityFinding{
		ID:       "perm-world-readable-key",
		Severity: "HIGH",
		Category: "permissions",
		Title:    "World-readable key",
		Status:   "open",
	})

	ctrl := newRemediationController(RemediationConfig{
		AutoRemediate:   true,
		Cooldown:        60 * time.Second,
		VaultURL:        vaultSrv.URL,
		RoutaT3URL:      routaSrv.URL,
		SelfCallbackURL: "https://localhost:8185/security/remediation_result",
		VaultTimeout:    2 * time.Second,
		RoutaTimeout:    5 * time.Second,
	}, secMon)

	entry, err := ctrl.DelegateFinding(context.Background(), finding, true)
	if !errors.Is(err, errVaultPrecheckFailed) {
		t.Fatalf("expected errVaultPrecheckFailed, got %v", err)
	}
	if entry["vault_verified"] != false || entry["delegated"] != false {
		t.Fatalf("expected vault_verified=false delegated=false, got %v", entry)
	}
	if atomic.LoadInt32(&routaCalls) != 0 {
		t.Fatalf("Routa MUST NOT be called when Vault pre-check fails (calls=%d)", routaCalls)
	}

	// Finding must remain open, not stuck in remediating
	for _, f := range secMon.ListFindings() {
		if f.ID == finding.ID && f.Status != "open" {
			t.Fatalf("expected finding status to remain 'open' after Vault precheck failure, got %q", f.Status)
		}
	}
}

func TestRemediationController_VaultTokenVerificationEnforced(t *testing.T) {
	var routaCalls int32
	vaultSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/alive":
			w.WriteHeader(http.StatusOK)
		case "/api/folders":
			if r.Header.Get("Authorization") != "Bearer valid-secret" {
				w.WriteHeader(http.StatusUnauthorized)
				return
			}
			w.WriteHeader(http.StatusOK)
			_, _ = w.Write([]byte(`{"data":[]}`))
		default:
			w.WriteHeader(http.StatusNotFound)
		}
	}))
	defer vaultSrv.Close()

	routaSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		atomic.AddInt32(&routaCalls, 1)
		_ = json.NewEncoder(w).Encode(map[string]interface{}{
			"task_id":        "t3-sec-1",
			"status":         "COMPLETED",
			"final_response": "Hardened key permissions",
		})
	}))
	defer routaSrv.Close()

	secMon := redundancy.NewSecurityMonitorWatchdog(nil, nil)
	finding := secMon.RecordFinding(redundancy.SecurityFinding{
		ID:       "tls-expired-cert",
		Severity: "CRITICAL",
		Category: "tls",
		Title:    "Expired cert",
		Status:   "open",
	})

	// Bad token -> blocked
	badCtrl := newRemediationController(RemediationConfig{
		VaultURL:   vaultSrv.URL,
		VaultToken: "wrong-token",
		RoutaT3URL: routaSrv.URL,
	}, secMon)
	if _, err := badCtrl.DelegateFinding(context.Background(), finding, false); !errors.Is(err, errVaultPrecheckFailed) {
		t.Fatalf("expected Vault auth check failure on invalid token, got %v", err)
	}
	if atomic.LoadInt32(&routaCalls) != 0 {
		t.Fatalf("Routa must not be called when Vault token is rejected")
	}

	// Valid token -> passes Vault pre-check & dispatches to Routa
	goodCtrl := newRemediationController(RemediationConfig{
		VaultURL:         vaultSrv.URL,
		VaultToken:       "valid-secret",
		VaultProjectName: "security-ops",
		RoutaT3URL:       routaSrv.URL,
		SelfCallbackURL:  "https://localhost:8185/security/remediation_result",
	}, secMon)
	entry, err := goodCtrl.DelegateFinding(context.Background(), finding, false)
	if err != nil {
		t.Fatalf("expected valid Vault token dispatch to succeed, got %v", err)
	}
	if entry["delegated"] != true || entry["vault_verified"] != true || entry["vault_auth_verified"] != true {
		t.Fatalf("unexpected entry: %v", entry)
	}
	if entry["task_id"] != "t3-sec-1" {
		t.Fatalf("expected task_id=t3-sec-1, got %v", entry["task_id"])
	}
}

func TestRemediationController_PerFindingCooldownAndSeverityFiltering(t *testing.T) {
	var routaCalls int32
	var lastPayload map[string]interface{}
	vaultSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer vaultSrv.Close()

	routaSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		atomic.AddInt32(&routaCalls, 1)
		_ = json.NewDecoder(r.Body).Decode(&lastPayload)
		_ = json.NewEncoder(w).Encode(map[string]interface{}{
			"task_id":        "t3-auto-1",
			"status":         "COMPLETED",
			"final_response": "Fixed",
		})
	}))
	defer routaSrv.Close()

	secMon := redundancy.NewSecurityMonitorWatchdog(nil, nil)
	now := time.Date(2026, 11, 29, 9, 0, 0, 0, time.UTC)

	ctrl := newRemediationController(RemediationConfig{
		AutoRemediate:    true,
		Cooldown:         5 * time.Minute,
		VaultURL:         vaultSrv.URL,
		VaultProjectName: "hive-sec",
		RoutaT3URL:       routaSrv.URL,
		SelfCallbackURL:  "https://localhost:8185/security/remediation_result",
	}, secMon)
	ctrl.nowFn = func() time.Time { return now }

	findings := []redundancy.SecurityFinding{
		secMon.RecordFinding(redundancy.SecurityFinding{ID: "f-high", Severity: "HIGH", Title: "High vuln", Status: "open"}),
		secMon.RecordFinding(redundancy.SecurityFinding{ID: "f-med", Severity: "MEDIUM", Title: "Medium vuln", Status: "open"}),
	}

	// Pass 1: f-high is delegated; f-med is ignored
	res1 := ctrl.AutoRemediateFindings(context.Background(), findings, true)
	if len(res1) != 1 || res1[0]["finding_id"] != "f-high" || res1[0]["delegated"] != true {
		t.Fatalf("unexpected pass 1 results: %v", res1)
	}
	if lastPayload["project_name"] != "hive-sec" || lastPayload["trigger_source"] != string(redundancy.TriggerSecurityAlert) {
		t.Fatalf("unexpected Routa payload: %v", lastPayload)
	}

	// Simulate finding reopening 1 minute later (still within 5m cooldown)
	now = now.Add(1 * time.Minute)
	secMon.MarkFindingOpen("f-high")
	findings[0].Status = "open"

	cooldowns := ctrl.ActiveCooldowns()
	if cooldowns["f-high"] <= 0 {
		t.Fatalf("expected active cooldown for f-high, got %v", cooldowns)
	}

	res2 := ctrl.AutoRemediateFindings(context.Background(), findings, true)
	if len(res2) != 1 || res2[0]["skipped"] != true || res2[0]["skip_reason"] != "cooldown_active" {
		t.Fatalf("expected cooldown skip on pass 2, got %v", res2)
	}
	if atomic.LoadInt32(&routaCalls) != 1 {
		t.Fatalf("Routa should not have been called during cooldown (calls=%d)", routaCalls)
	}

	// Advance clock past 5m cooldown -> allowed to dispatch again
	now = now.Add(5 * time.Minute)
	res3 := ctrl.AutoRemediateFindings(context.Background(), findings, true)
	if len(res3) != 1 || res3[0]["delegated"] != true {
		t.Fatalf("expected dispatch after cooldown expiry, got %v", res3)
	}
	if atomic.LoadInt32(&routaCalls) != 2 {
		t.Fatalf("expected 2 total Routa calls after cooldown expiry, got %d", routaCalls)
	}
}
