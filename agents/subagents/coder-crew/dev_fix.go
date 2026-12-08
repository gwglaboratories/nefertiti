package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"os"
	"os/exec"
	"strings"
	"time"

	"agents/redundancy"
)

// DevFixRequest is the payload sent by Queen Coordinator's devFixHook to POST /dev/fix.
type DevFixRequest struct {
	FailedAgent string `json:"failed_agent"`
	Reason      string `json:"reason"`
	TargetURL   string `json:"target_url"`
}

// DevFixResult is the structured remediation outcome returned by POST /dev/fix.
type DevFixResult struct {
	Status          string   `json:"status"`
	FailedAgent     string   `json:"failed_agent"`
	TargetRecovered bool     `json:"target_recovered"`
	Diagnostics     []string `json:"diagnostics"`
	TotalFixes      int      `json:"total_fixes,omitempty"`
	Message         string   `json:"message,omitempty"`
	Error           string   `json:"error,omitempty"`
}

// DevFixExecutor executes Standard Agent remediation cycles with:
// 1. Target /recover + JSON-aware /health verification.
// 2. Controlled systemd restart fallback whenever /recover fails (network OR HTTP >= 400)
//    OR post-recover /health remains unhealthy.
// 3. Real health probing (and restart fallback) for non-Go external agents (hermes, guardrails, routa, laya, vaultwarden)
//    instead of blindly assuming recovery succeeded.
type DevFixExecutor struct {
	mtlsClient       *http.Client
	plainClient      *http.Client
	hiveAddr         string
	restartFn        func(unit string) (string, error)
	sleepFn          func(d time.Duration)
	pollAttempts     int
	pollInterval     time.Duration
	externalHealthFn func(agent string) string
}

func newDevFixExecutor(mtlsClient *http.Client, hiveAddr string) *DevFixExecutor {
	return &DevFixExecutor{
		mtlsClient:   mtlsClient,
		plainClient:  &http.Client{Timeout: 8 * time.Second},
		hiveAddr:     strings.TrimRight(hiveAddr, "/"),
		restartFn:    defaultSystemdRestart,
		sleepFn:      time.Sleep,
		pollAttempts: 4,
		pollInterval: 2 * time.Second,
	}
}

func defaultSystemdRestart(unit string) (string, error) {
	out, err := exec.Command("systemctl", "restart", unit).CombinedOutput()
	return strings.TrimSpace(string(out)), err
}

func (e *DevFixExecutor) postHiveEvent(path string, payload map[string]interface{}) {
	if e.hiveAddr == "" || e.mtlsClient == nil {
		return
	}
	if body, err := json.Marshal(payload); err == nil {
		if rResp, rErr := e.mtlsClient.Post(e.hiveAddr+path, "application/json", bytes.NewReader(body)); rErr == nil {
			rResp.Body.Close()
		}
	}
}

// probeHealth verifies an HTTP/HTTPS /health endpoint returns < 400 and does not report status="failed"|"degraded".
func probeHealth(client *http.Client, healthURL string) (bool, string) {
	if client == nil {
		return false, "http client nil"
	}
	resp, err := client.Get(healthURL)
	if err != nil {
		return false, fmt.Sprintf("err=%v", err)
	}
	defer resp.Body.Close()

	var body struct {
		Status string `json:"status"`
		Reason string `json:"reason"`
	}
	_ = json.NewDecoder(resp.Body).Decode(&body)
	st := strings.ToLower(strings.TrimSpace(body.Status))
	if resp.StatusCode >= 400 {
		return false, fmt.Sprintf("http=%d", resp.StatusCode)
	}
	if st == "failed" || st == "degraded" || st == "unhealthy" || st == "error" {
		if body.Reason != "" {
			return false, fmt.Sprintf("http=%d status=%s (%s)", resp.StatusCode, st, body.Reason)
		}
		return false, fmt.Sprintf("http=%d status=%s", resp.StatusCode, st)
	}
	return true, fmt.Sprintf("http=%d", resp.StatusCode)
}

// resolveExternalHealthURL returns the local HTTP health endpoint for non-Go Hive services.
func resolveExternalHealthURL(agent string) string {
	switch strings.ToLower(strings.TrimSpace(agent)) {
	case "hermes", "hermes_agent", "hermes-gateway":
		if v := strings.TrimSpace(os.Getenv("HERMES_HEALTH_URL")); v != "" {
			return v
		}
		return "http://127.0.0.1:8642/health"
	case "guardrails", "guardrails_engine", "nemo_guardrails":
		if v := strings.TrimSpace(os.Getenv("GUARDRAILS_HEALTH_URL")); v != "" {
			return v
		}
		return "http://127.0.0.1:8000/health"
	case "routa", "routa_gateway", "routa_engine", "routa-engine":
		if v := strings.TrimSpace(os.Getenv("ROUTA_HEALTH_URL")); v != "" {
			return v
		}
		return "http://127.0.0.1:3211/health"
	case "laya", "laya_engine", "laya-engine":
		if v := strings.TrimSpace(os.Getenv("LAYA_HEALTH_URL")); v != "" {
			return v
		}
		return "http://127.0.0.1:8088/health"
	case "vaultwarden", "vault":
		base := strings.TrimRight(strings.TrimSpace(os.Getenv("VAULTWARDEN_URL")), "/")
		if base == "" {
			base = "http://127.0.0.1:8085"
		}
		return base + "/alive"
	default:
		return ""
	}
}

func (e *DevFixExecutor) trySystemdRestartAndPoll(
	agent string,
	healthClient *http.Client,
	healthURL string,
	diagnostics *[]string,
) bool {
	svc := mapAgentToSystemdUnit(agent)
	if svc == "" || e.restartFn == nil {
		*diagnostics = append(*diagnostics, fmt.Sprintf("systemd_restart_skipped=no_unit_for_%s", agent))
		return false
	}

	out, rErr := e.restartFn(svc)
	if rErr != nil {
		*diagnostics = append(*diagnostics, fmt.Sprintf("systemd_restart_err=%v (%s)", rErr, out))
		return false
	}
	*diagnostics = append(*diagnostics, fmt.Sprintf("systemd_restarted=%s", svc))

	attempts := e.pollAttempts
	if attempts < 1 {
		attempts = 1
	}
	for i := 0; i < attempts; i++ {
		if e.sleepFn != nil && e.pollInterval > 0 {
			e.sleepFn(e.pollInterval)
		}
		if ok, detail := probeHealth(healthClient, healthURL); ok {
			*diagnostics = append(*diagnostics, fmt.Sprintf("post_restart_health_ok(%s)", detail))
			return true
		} else if i == attempts-1 {
			*diagnostics = append(*diagnostics, fmt.Sprintf("post_restart_health_failed(%s)", detail))
		}
	}
	return false
}

// Execute runs a full remediation cycle for req and reports lifecycle events to Hive Monitor.
func (e *DevFixExecutor) Execute(req DevFixRequest, devStatus redundancy.HealthStatus) DevFixResult {
	devProcID := fmt.Sprintf("dev-fix-%d", time.Now().UnixNano())

	// core.png: Dev Agent Executes Dev Process -> feeds into Hive Integrity Monitor
	e.postHiveEvent("/processes/register", map[string]interface{}{
		"id":                devProcID,
		"name":              fmt.Sprintf("Dev Fix (%s)", req.FailedAgent),
		"target_agent":      "coder_crew",
		"trigger_source":    string(redundancy.TriggerTier3Request),
		"stall_timeout_sec": 60,
	})

	diagnostics := make([]string, 0)
	recoveredTarget := false

	isSelfVerification := redundancy.ClassifyAgent(req.FailedAgent) == redundancy.CategoryDevelopmentAgent
	if isSelfVerification {
		// Post-Queen recovery verification: verify Dev Agent is healthy instead of calling /recover on itself
		recoveredTarget = (devStatus == redundancy.StatusHealthy)
		diagnostics = append(diagnostics, fmt.Sprintf("self_health_verified=%v", recoveredTarget))
	} else if strings.TrimSpace(req.TargetURL) != "" {
		targetBase := strings.TrimRight(strings.TrimSpace(req.TargetURL), "/")
		healthURL := targetBase + "/health"
		recBody, _ := json.Marshal(map[string]string{"healed_by": string(redundancy.RoleDevAgent)})

		resp, err := e.mtlsClient.Post(targetBase+"/recover", "application/json", bytes.NewReader(recBody))
		if err == nil {
			recOK := resp.StatusCode < 400
			resp.Body.Close()
			diagnostics = append(diagnostics, fmt.Sprintf("recover_http=%d", resp.StatusCode))
			if recOK {
				ok, detail := probeHealth(e.mtlsClient, healthURL)
				diagnostics = append(diagnostics, fmt.Sprintf("post_recover_health_%v(%s)", ok, detail))
				recoveredTarget = ok
			}
		} else {
			diagnostics = append(diagnostics, fmt.Sprintf("recover_err=%v", err))
			log.Printf("CoderCrew Dev Process: Target /recover call failed for %s: %v", targetBase, err)
		}

		// Fix #3: Always fall back to controlled systemd restart when /recover failed (network OR HTTP >= 400)
		// OR when post-recover /health still reports unhealthy.
		if !recoveredTarget {
			recoveredTarget = e.trySystemdRestartAndPoll(req.FailedAgent, e.mtlsClient, healthURL, &diagnostics)
		}
	} else {
		// Fix #4: Real health verification for non-Go/external agents instead of blindly setting recoveredTarget=true.
		extURL := ""
		if e.externalHealthFn != nil {
			extURL = e.externalHealthFn(req.FailedAgent)
		} else {
			extURL = resolveExternalHealthURL(req.FailedAgent)
		}

		if extURL == "" {
			diagnostics = append(diagnostics, fmt.Sprintf("unknown_target_agent=%s (no health endpoint)", req.FailedAgent))
			recoveredTarget = false
		} else {
			ok, detail := probeHealth(e.plainClient, extURL)
			diagnostics = append(diagnostics, fmt.Sprintf("external_health_%v(%s,%s)", ok, extURL, detail))
			if ok {
				recoveredTarget = true
			} else {
				recoveredTarget = e.trySystemdRestartAndPoll(req.FailedAgent, e.plainClient, extURL, &diagnostics)
			}
		}
	}

	if !recoveredTarget {
		e.postHiveEvent("/processes/error", map[string]interface{}{
			"id":           devProcID,
			"target_agent": "coder_crew",
			"error":        fmt.Sprintf("Failed to recover target agent '%s'", req.FailedAgent),
		})
		return DevFixResult{
			Status:          "failed",
			FailedAgent:     req.FailedAgent,
			TargetRecovered: false,
			Diagnostics:     diagnostics,
			Error:           fmt.Sprintf("Target agent '%s' did not recover or failed health verification", req.FailedAgent),
		}
	}

	// Clear isolated tasks for the recovered agent on Hive Integrity Monitor before Queen runs /audit
	e.postHiveEvent("/processes/resolve", map[string]interface{}{"target_agent": req.FailedAgent})
	e.postHiveEvent("/processes/complete", map[string]interface{}{"id": devProcID})

	return DevFixResult{
		Status:          "fixed",
		FailedAgent:     req.FailedAgent,
		TargetRecovered: true,
		Diagnostics:     diagnostics,
		Message:         fmt.Sprintf("Dev Agent executed fix & verification cycle for %s", req.FailedAgent),
	}
}
