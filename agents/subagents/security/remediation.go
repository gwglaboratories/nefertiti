package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"math"
	"net/http"
	"os"
	"strconv"
	"strings"
	"sync"
	"time"

	"agents/redundancy"
)

var errVaultPrecheckFailed = errors.New("vault pre-check failed")

// RemediationConfig controls Security Agent -> Vault -> Routa auto-remediation behavior.
type RemediationConfig struct {
	AutoRemediate    bool
	Cooldown         time.Duration
	VaultURL         string
	VaultToken       string
	VaultProjectName string
	RoutaT3URL       string
	SelfCallbackURL  string
	VaultTimeout     time.Duration
	RoutaTimeout     time.Duration
}

// VaultPrecheckResult summarizes the explicit Vault verification gate before Routa dispatch.
type VaultPrecheckResult struct {
	OK           bool   `json:"ok"`
	VaultURL     string `json:"vault_url"`
	HTTPStatus   int    `json:"http_status"`
	AuthVerified bool   `json:"auth_verified"`
	Detail       string `json:"detail"`
}

func parseEnvBool(key string, fallback bool) bool {
	raw := strings.TrimSpace(strings.ToLower(os.Getenv(key)))
	if raw == "" {
		return fallback
	}
	switch raw {
	case "1", "true", "yes", "on":
		return true
	case "0", "false", "no", "off":
		return false
	default:
		return fallback
	}
}

func parseEnvDurationSec(key string, fallbackSec int) time.Duration {
	raw := strings.TrimSpace(os.Getenv(key))
	if raw == "" {
		return time.Duration(fallbackSec) * time.Second
	}
	sec, err := strconv.Atoi(raw)
	if err != nil || sec < 0 {
		return time.Duration(fallbackSec) * time.Second
	}
	return time.Duration(sec) * time.Second
}

func loadRemediationConfig(secSelfBase string) RemediationConfig {
	routaT3URL := strings.TrimRight(strings.TrimSpace(os.Getenv("ROUTA_ENGINE_URL")), "/")
	if routaT3URL == "" {
		routaT3URL = "http://127.0.0.1:3211/api/v1/t3/execute"
	}
	vaultURL := strings.TrimRight(strings.TrimSpace(os.Getenv("VAULTWARDEN_URL")), "/")
	if vaultURL == "" {
		vaultURL = "http://127.0.0.1:8085"
	}
	vaultToken := strings.TrimSpace(os.Getenv("SECURITY_VAULT_TOKEN"))
	if vaultToken == "" {
		vaultToken = strings.TrimSpace(os.Getenv("VAULTWARDEN_TOKEN"))
	}
	return RemediationConfig{
		AutoRemediate:    parseEnvBool("SECURITY_AUTO_REMEDIATE", false),
		Cooldown:         parseEnvDurationSec("SECURITY_REMEDIATE_COOLDOWN_SEC", 600),
		VaultURL:         vaultURL,
		VaultToken:       vaultToken,
		VaultProjectName: strings.TrimSpace(os.Getenv("SECURITY_VAULT_PROJECT_NAME")),
		RoutaT3URL:       routaT3URL,
		SelfCallbackURL:  strings.TrimRight(secSelfBase, "/") + "/security/remediation_result",
		VaultTimeout:     parseEnvDurationSec("SECURITY_VAULT_PRECHECK_TIMEOUT_SEC", 5),
		RoutaTimeout:     120 * time.Second,
	}
}

// RemediationController coordinates explicit Vault pre-checks, per-finding cooldowns,
// and Routa Security Trigger dispatch for both background auto-remediation and manual endpoints.
type RemediationController struct {
	mu          sync.Mutex
	cfg         RemediationConfig
	secMonitor  *redundancy.SecurityMonitorWatchdog
	vaultClient *http.Client
	routaClient *http.Client
	cooldowns   map[string]time.Time
	inFlight    map[string]bool
	nowFn       func() time.Time
}

func newRemediationController(cfg RemediationConfig, secMonitor *redundancy.SecurityMonitorWatchdog) *RemediationController {
	if cfg.VaultTimeout <= 0 {
		cfg.VaultTimeout = 5 * time.Second
	}
	if cfg.RoutaTimeout <= 0 {
		cfg.RoutaTimeout = 120 * time.Second
	}
	return &RemediationController{
		cfg:         cfg,
		secMonitor:  secMonitor,
		vaultClient: &http.Client{Timeout: cfg.VaultTimeout},
		routaClient: &http.Client{Timeout: cfg.RoutaTimeout},
		cooldowns:   make(map[string]time.Time),
		inFlight:    make(map[string]bool),
		nowFn:       time.Now,
	}
}

func (c *RemediationController) AutoRemediateEnabled() bool {
	return c.cfg.AutoRemediate
}

func (c *RemediationController) Config() RemediationConfig {
	return c.cfg
}

// VerifyVaultPrecheck enforces the core.png Vault gate before dispatching remediation to Routa:
// 1. Probes Vaultwarden health (/alive, falling back to / if 404), failing closed if unreachable or HTTP >= 400.
// 2. If a Vault bearer token is configured, additionally verifies credential access against /api/folders.
func (c *RemediationController) VerifyVaultPrecheck(ctx context.Context) (VaultPrecheckResult, error) {
	vaultURL := strings.TrimRight(strings.TrimSpace(c.cfg.VaultURL), "/")
	res := VaultPrecheckResult{VaultURL: vaultURL}
	if vaultURL == "" {
		res.Detail = "VAULTWARDEN_URL is not configured"
		return res, fmt.Errorf("%w: %s", errVaultPrecheckFailed, res.Detail)
	}

	probe := func(endpoint string) (*http.Response, error) {
		req, err := http.NewRequestWithContext(ctx, http.MethodGet, endpoint, nil)
		if err != nil {
			return nil, err
		}
		return c.vaultClient.Do(req)
	}

	resp, err := probe(vaultURL + "/alive")
	if err == nil && resp.StatusCode == http.StatusNotFound {
		resp.Body.Close()
		resp, err = probe(vaultURL)
	}
	if err != nil {
		res.Detail = fmt.Sprintf("Vaultwarden at %s unreachable: %v", vaultURL, err)
		return res, fmt.Errorf("%w: %s", errVaultPrecheckFailed, res.Detail)
	}
	res.HTTPStatus = resp.StatusCode
	resp.Body.Close()
	if resp.StatusCode >= 400 {
		res.Detail = fmt.Sprintf("Vaultwarden at %s returned HTTP %d", vaultURL, resp.StatusCode)
		return res, fmt.Errorf("%w: %s", errVaultPrecheckFailed, res.Detail)
	}

	// Optional authenticated Vault verification when token is configured
	if c.cfg.VaultToken != "" {
		authReq, aErr := http.NewRequestWithContext(ctx, http.MethodGet, vaultURL+"/api/folders", nil)
		if aErr != nil {
			res.Detail = fmt.Sprintf("failed constructing Vault auth request: %v", aErr)
			return res, fmt.Errorf("%w: %s", errVaultPrecheckFailed, res.Detail)
		}
		authReq.Header.Set("Authorization", "Bearer "+c.cfg.VaultToken)
		authResp, aErr := c.vaultClient.Do(authReq)
		if aErr != nil {
			res.Detail = fmt.Sprintf("Vaultwarden credential check failed: %v", aErr)
			return res, fmt.Errorf("%w: %s", errVaultPrecheckFailed, res.Detail)
		}
		authStatus := authResp.StatusCode
		authResp.Body.Close()
		if authStatus < 200 || authStatus >= 300 {
			res.HTTPStatus = authStatus
			res.Detail = fmt.Sprintf("Vaultwarden credential verification rejected with HTTP %d", authStatus)
			return res, fmt.Errorf("%w: %s", errVaultPrecheckFailed, res.Detail)
		}
		res.AuthVerified = true
	} else if hasFreshVaultCacheToken("/tmp/vaultwarden_system_token.json", c.nowFn()) {
		res.AuthVerified = true
	}

	res.OK = true
	res.Detail = "Vaultwarden health & readiness verified"
	return res, nil
}

func hasFreshVaultCacheToken(cachePath string, now time.Time) bool {
	raw, err := os.ReadFile(cachePath)
	if err != nil {
		return false
	}
	var data struct {
		AccessToken string  `json:"access_token"`
		ExpiresAt   float64 `json:"expires_at"`
	}
	if err := json.Unmarshal(raw, &data); err != nil {
		return false
	}
	return strings.TrimSpace(data.AccessToken) != "" && data.ExpiresAt > float64(now.Unix()+60)
}

func (c *RemediationController) tryAcquireFinding(findingID string, enforceCooldown bool) (skipReason string, remainingSec int, ok bool) {
	c.mu.Lock()
	defer c.mu.Unlock()

	now := c.nowFn()
	if c.inFlight[findingID] {
		return "in_flight", 0, false
	}
	if enforceCooldown && c.cfg.Cooldown > 0 {
		if last, exists := c.cooldowns[findingID]; exists {
			elapsed := now.Sub(last)
			if elapsed < c.cfg.Cooldown {
				rem := int(math.Ceil((c.cfg.Cooldown - elapsed).Seconds()))
				if rem < 1 {
					rem = 1
				}
				return "cooldown_active", rem, false
			}
		}
	}
	c.inFlight[findingID] = true
	c.cooldowns[findingID] = now
	return "", 0, true
}

func (c *RemediationController) releaseFinding(findingID string) {
	c.mu.Lock()
	delete(c.inFlight, findingID)
	c.mu.Unlock()
}

// ActiveCooldowns returns a map of finding ID -> remaining cooldown seconds.
func (c *RemediationController) ActiveCooldowns() map[string]int {
	c.mu.Lock()
	defer c.mu.Unlock()
	out := make(map[string]int)
	if c.cfg.Cooldown <= 0 {
		return out
	}
	now := c.nowFn()
	for id, last := range c.cooldowns {
		elapsed := now.Sub(last)
		if elapsed < c.cfg.Cooldown {
			rem := int(math.Ceil((c.cfg.Cooldown - elapsed).Seconds()))
			if rem > 0 {
				out[id] = rem
			}
		}
	}
	return out
}

// DelegateFinding enforces per-finding cooldown (when enforceCooldown=true), performs an explicit
// Vault pre-check, and dispatches the security finding to Routa's T3 Security Trigger endpoint.
func (c *RemediationController) DelegateFinding(
	ctx context.Context,
	finding redundancy.SecurityFinding,
	enforceCooldown bool,
) (map[string]interface{}, error) {
	entry := map[string]interface{}{
		"finding_id":     finding.ID,
		"delegated":      false,
		"vault_verified": false,
	}

	if skipReason, remSec, acquired := c.tryAcquireFinding(finding.ID, enforceCooldown); !acquired {
		entry["skipped"] = true
		entry["skip_reason"] = skipReason
		if remSec > 0 {
			entry["cooldown_remaining_sec"] = remSec
		}
		return entry, nil
	}
	defer c.releaseFinding(finding.ID)

	// core.png Gate: Delegate Vulnerability Remediation -> Vault -> Delegate Goal to Routa
	vaultRes, vErr := c.VerifyVaultPrecheck(ctx)
	entry["vault_verified"] = vaultRes.OK
	entry["vault_auth_verified"] = vaultRes.AuthVerified
	if vErr != nil {
		entry["error"] = vErr.Error()
		if c.secMonitor != nil {
			c.secMonitor.MarkFindingOpen(finding.ID)
		}
		log.Printf("Jacque Security Agent: Blocked remediation dispatch for finding=%s — %v", finding.ID, vErr)
		return entry, vErr
	}

	if c.secMonitor != nil {
		c.secMonitor.MarkFindingRemediating(finding.ID, "dispatching")
	}

	prompt := fmt.Sprintf(
		"SECURITY REMEDIATION TRIGGER (Finding ID: %s, Severity: %s, Category: %s): %s. Target: %s. Details: %s. Vault pre-check verified (%s). Retrieve required Vault credentials if needed, formulate and execute safe remediation steps, and provide a verification report.",
		finding.ID, finding.Severity, finding.Category, finding.Title, finding.Target, finding.Description, vaultRes.VaultURL,
	)
	payload := map[string]interface{}{
		"prompt":                prompt,
		"user_name":             "jacque-security-agent",
		"framework":             "hermes",
		"mode":                  "live",
		"trigger_source":        string(redundancy.TriggerSecurityAlert),
		"finding_id":            finding.ID,
		"security_callback_url": c.cfg.SelfCallbackURL,
	}
	if c.cfg.VaultProjectName != "" {
		payload["project_name"] = c.cfg.VaultProjectName
	}

	raw, _ := json.Marshal(payload)
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.cfg.RoutaT3URL, bytes.NewReader(raw))
	if err != nil {
		if c.secMonitor != nil {
			c.secMonitor.MarkFindingOpen(finding.ID)
		}
		entry["error"] = err.Error()
		return entry, err
	}
	req.Header.Set("Content-Type", "application/json")

	resp, err := c.routaClient.Do(req)
	if err != nil {
		if c.secMonitor != nil {
			c.secMonitor.MarkFindingOpen(finding.ID)
		}
		entry["error"] = err.Error()
		return entry, err
	}
	defer resp.Body.Close()

	var res struct {
		TaskID        string `json:"task_id"`
		Status        string `json:"status"`
		FinalResponse string `json:"final_response"`
		Detail        string `json:"detail"`
	}
	_ = json.NewDecoder(resp.Body).Decode(&res)
	if resp.StatusCode >= 400 {
		if c.secMonitor != nil {
			c.secMonitor.MarkFindingOpen(finding.ID)
		}
		rErr := fmt.Errorf("routa returned HTTP %d: %s", resp.StatusCode, res.Detail)
		entry["task_id"] = res.TaskID
		entry["error"] = rErr.Error()
		return entry, rErr
	}

	if c.secMonitor != nil {
		c.secMonitor.MarkFindingRemediating(finding.ID, res.TaskID)
	}
	entry["delegated"] = true
	entry["task_id"] = res.TaskID
	entry["summary"] = res.FinalResponse
	return entry, nil
}

// AutoRemediateFindings dispatches open CRITICAL/HIGH findings to Routa with cooldown & Vault gating.
func (c *RemediationController) AutoRemediateFindings(
	ctx context.Context,
	findings []redundancy.SecurityFinding,
	enforceCooldown bool,
) []map[string]interface{} {
	results := make([]map[string]interface{}, 0)
	for _, f := range findings {
		sev := strings.ToUpper(strings.TrimSpace(f.Severity))
		if f.Status != "open" || (sev != "CRITICAL" && sev != "HIGH") {
			continue
		}
		entry, err := c.DelegateFinding(ctx, f, enforceCooldown)
		if err != nil {
			log.Printf("Jacque Auto-Remediation: finding=%s failed: %v", f.ID, err)
		} else if skipped, _ := entry["skipped"].(bool); skipped {
			log.Printf("Jacque Auto-Remediation: finding=%s skipped (%v, remaining=%vs)",
				f.ID, entry["skip_reason"], entry["cooldown_remaining_sec"])
		} else {
			log.Printf("Jacque Auto-Remediation: finding=%s delegated to Routa (task_id=%v, vault_verified=%v)",
				f.ID, entry["task_id"], entry["vault_verified"])
		}
		results = append(results, entry)
	}
	return results
}
