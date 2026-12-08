package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"strings"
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

// Integration test for Bug #1: Routa invokes /security/remediation_result BEFORE returning HTTP 200
// to DelegateFinding. Final finding status MUST stay "remediated" (never overwritten back to "remediating").
func TestRemediationController_Integration_CallbackBeforeSyncResponsePreservesRemediated(t *testing.T) {
	secMon := redundancy.NewSecurityMonitorWatchdog(nil, nil)
	finding := secMon.RecordFinding(redundancy.SecurityFinding{
		ID:       "vuln-sync-race",
		Severity: "CRITICAL",
		Category: "tls",
		Title:    "Expired leaf certificate",
		Target:   "/opt/nefertiti/certs/server.crt",
		Status:   "open",
	})

	// Real HTTP server hosting Security Agent's /security/remediation_result callback endpoint
	callbackHits := int32(0)
	secCallbackSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		atomic.AddInt32(&callbackHits, 1)
		newRemediationResultHandler(secMon)(w, r)
	}))
	defer secCallbackSrv.Close()

	vaultSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer vaultSrv.Close()

	// Real HTTP server simulating Routa T3 Gateway: calls back /security/remediation_result BEFORE returning HTTP 200
	routaSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var req map[string]interface{}
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		cbURL, _ := req["security_callback_url"].(string)
		cbPayload, _ := json.Marshal(map[string]interface{}{
			"finding_id":     req["finding_id"],
			"task_id":        "t3-race-task-99",
			"status":         "COMPLETED",
			"final_response": "Renewed leaf certificate and verified mTLS handshake.",
		})
		cbResp, err := http.Post(cbURL, "application/json", bytes.NewReader(cbPayload))
		if err != nil {
			t.Errorf("simulated Routa callback failed: %v", err)
		} else {
			cbResp.Body.Close()
		}

		// Now return HTTP 200 synchronously to DelegateFinding
		_ = json.NewEncoder(w).Encode(map[string]interface{}{
			"task_id":        "t3-race-task-99",
			"status":         "COMPLETED",
			"final_response": "Renewed leaf certificate and verified mTLS handshake.",
		})
	}))
	defer routaSrv.Close()

	ctrl := newRemediationController(RemediationConfig{
		AutoRemediate:   true,
		Cooldown:        60 * time.Second,
		VaultURL:        vaultSrv.URL,
		RoutaT3URL:      routaSrv.URL,
		SelfCallbackURL: secCallbackSrv.URL + "/security/remediation_result",
		VaultTimeout:    2 * time.Second,
		RoutaTimeout:    10 * time.Second,
	}, secMon)

	entry, err := ctrl.DelegateFinding(context.Background(), finding, false)
	if err != nil {
		t.Fatalf("expected DelegateFinding to succeed, got %v", err)
	}
	if atomic.LoadInt32(&callbackHits) != 1 {
		t.Fatalf("expected 1 callback hit before HTTP response, got %d", callbackHits)
	}
	if entry["delegated"] != true || entry["remediation_status"] != "remediated" {
		t.Fatalf("expected delegated=true remediation_status=remediated, got %v", entry)
	}

	got, ok := secMon.GetFinding(finding.ID)
	if !ok {
		t.Fatalf("finding %s missing", finding.ID)
	}
	if got.Status != "remediated" {
		t.Fatalf("Bug #1 regression: finding status was overwritten to %q instead of staying 'remediated'", got.Status)
	}
	if got.RemediationTaskID != "t3-race-task-99" {
		t.Fatalf("expected task_id=t3-race-task-99, got %q", got.RemediationTaskID)
	}
	if got.RemediatedAt.IsZero() {
		t.Fatalf("expected RemediatedAt timestamp to be populated")
	}
}

// Integration test for Bug #2: Failed Routa execution (both callback status=FAILED and HTTP 200 status=FAILED)
// MUST reopen the finding with diagnostic report and MUST NOT mark it "remediated".
func TestRemediationController_Integration_FailedCallbackAndFailedRoutaResponseReopenFinding(t *testing.T) {
	secMon := redundancy.NewSecurityMonitorWatchdog(nil, nil)
	finding := secMon.RecordFinding(redundancy.SecurityFinding{
		ID:       "vuln-failed-fix",
		Severity: "HIGH",
		Category: "permissions",
		Title:    "World-readable private key",
		Status:   "open",
	})

	secCallbackSrv := httptest.NewServer(newRemediationResultHandler(secMon))
	defer secCallbackSrv.Close()

	vaultSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer vaultSrv.Close()

	routaSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var req map[string]interface{}
		_ = json.NewDecoder(r.Body).Decode(&req)
		cbURL, _ := req["security_callback_url"].(string)

		// Routa sends FAILED callback first
		cbPayload, _ := json.Marshal(map[string]interface{}{
			"finding_id":     req["finding_id"],
			"task_id":        "t3-failed-task-7",
			"status":         "FAILED",
			"final_response": "Guardrails blocked unverified remediation command.",
		})
		cbResp, err := http.Post(cbURL, "application/json", bytes.NewReader(cbPayload))
		if err != nil {
			t.Errorf("callback failed: %v", err)
		} else {
			var cbOut map[string]interface{}
			_ = json.NewDecoder(cbResp.Body).Decode(&cbOut)
			cbResp.Body.Close()
			if cbOut["remediated"] != false || cbOut["status"] != "remediation_failed_reopened" {
				t.Errorf("unexpected failed callback response: %v", cbOut)
			}
		}

		// And returns HTTP 200 with status=FAILED (matches FastAPI T3ExecutionResponse)
		_ = json.NewEncoder(w).Encode(map[string]interface{}{
			"task_id":        "t3-failed-task-7",
			"status":         "FAILED",
			"final_response": "Guardrails blocked unverified remediation command.",
		})
	}))
	defer routaSrv.Close()

	ctrl := newRemediationController(RemediationConfig{
		AutoRemediate:   true,
		Cooldown:        60 * time.Second,
		VaultURL:        vaultSrv.URL,
		RoutaT3URL:      routaSrv.URL,
		SelfCallbackURL: secCallbackSrv.URL,
		VaultTimeout:    2 * time.Second,
		RoutaTimeout:    10 * time.Second,
	}, secMon)

	entry, err := ctrl.DelegateFinding(context.Background(), finding, false)
	if !errors.Is(err, errRemediationFailed) {
		t.Fatalf("expected errRemediationFailed on FAILED Routa response, got %v", err)
	}
	if entry["delegated"] != false || entry["remediation_status"] != "failed" {
		t.Fatalf("expected delegated=false remediation_status=failed, got %v", entry)
	}

	got, ok := secMon.GetFinding(finding.ID)
	if !ok {
		t.Fatalf("finding %s missing", finding.ID)
	}
	if got.Status != "open" {
		t.Fatalf("Bug #2 regression: failed remediation must reopen finding to 'open', got %q", got.Status)
	}
	if !got.RemediatedAt.IsZero() {
		t.Fatalf("failed remediation must not set RemediatedAt")
	}
	if !strings.Contains(got.RemediationReport, "Guardrails blocked unverified remediation command") {
		t.Fatalf("expected failure details recorded in RemediationReport, got %q", got.RemediationReport)
	}
}

// Integration test: Async/in-progress Routa response marks "remediating", then delayed callback completes it.
func TestRemediationController_Integration_AsyncRoutaThenCallbackCompletes(t *testing.T) {
	secMon := redundancy.NewSecurityMonitorWatchdog(nil, nil)
	finding := secMon.RecordFinding(redundancy.SecurityFinding{
		ID:       "vuln-async-1",
		Severity: "HIGH",
		Title:    "Async remediation test",
		Status:   "open",
	})

	secCallbackSrv := httptest.NewServer(newRemediationResultHandler(secMon))
	defer secCallbackSrv.Close()

	vaultSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer vaultSrv.Close()

	routaSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		_ = json.NewEncoder(w).Encode(map[string]interface{}{
			"task_id": "t3-async-42",
			"status":  "RUNNING",
		})
	}))
	defer routaSrv.Close()

	ctrl := newRemediationController(RemediationConfig{
		VaultURL:        vaultSrv.URL,
		RoutaT3URL:      routaSrv.URL,
		SelfCallbackURL: secCallbackSrv.URL,
	}, secMon)

	entry, err := ctrl.DelegateFinding(context.Background(), finding, false)
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if entry["remediation_status"] != "remediating" {
		t.Fatalf("expected remediation_status=remediating, got %v", entry)
	}
	got, _ := secMon.GetFinding(finding.ID)
	if got.Status != "remediating" {
		t.Fatalf("expected status=remediating before callback, got %q", got.Status)
	}

	// Now deliver delayed COMPLETED callback
	cbBody, _ := json.Marshal(map[string]interface{}{
		"finding_id":     finding.ID,
		"task_id":        "t3-async-42",
		"status":         "COMPLETED",
		"final_response": "Patched asynchronously",
	})
	resp, err := http.Post(secCallbackSrv.URL, "application/json", bytes.NewReader(cbBody))
	if err != nil {
		t.Fatalf("callback post failed: %v", err)
	}
	resp.Body.Close()

	gotAfter, _ := secMon.GetFinding(finding.ID)
	if gotAfter.Status != "remediated" || gotAfter.RemediationReport != "Patched asynchronously" {
		t.Fatalf("expected remediated after delayed callback, got %+v", gotAfter)
	}
}

// Unit test for Bug #3: Timeout aligns with Routa/Hermes 600s ceiling (+margin) and supports env override.
func TestRemediationController_TimeoutDefaultsAndEnvOverride(t *testing.T) {
	t.Setenv("SECURITY_ROUTA_TIMEOUT_SEC", "")
	cfg := loadRemediationConfig("https://localhost:8185")
	if cfg.RoutaTimeout != 620*time.Second {
		t.Fatalf("expected default RoutaTimeout=620s (matching Routa 600s + headroom), got %v", cfg.RoutaTimeout)
	}

	ctrl := newRemediationController(cfg, nil)
	bgSingle := ctrl.BackgroundBatchTimeout(1)
	if bgSingle <= 600*time.Second {
		t.Fatalf("expected BackgroundBatchTimeout(1) > 600s, got %v", bgSingle)
	}
	bgMany := ctrl.BackgroundBatchTimeout(10)
	if bgMany != maxBgBatchTimeout {
		t.Fatalf("expected BackgroundBatchTimeout(10) capped at %v, got %v", maxBgBatchTimeout, bgMany)
	}

	t.Setenv("SECURITY_ROUTA_TIMEOUT_SEC", "450")
	cfgOverride := loadRemediationConfig("https://localhost:8185")
	if cfgOverride.RoutaTimeout != 450*time.Second {
		t.Fatalf("expected env override RoutaTimeout=450s, got %v", cfgOverride.RoutaTimeout)
	}
}
