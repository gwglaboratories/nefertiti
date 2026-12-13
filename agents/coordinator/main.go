package main

import (
	"bytes"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"encoding/pem"
	"fmt"
	"log"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"time"

	"gopkg.in/yaml.v3"

	"agents/coordinator/api"
	"agents/coordinator/models"
	"agents/coordinator/repository"
	"agents/coordinator/services"
	"agents/redundancy"
)

func loadConfig() *models.Config {
	cfg := &models.Config{}
	cfg.Server.Addr = ":8181"
	cfg.Server.CertFile = "certs/coordinator.crt"
	cfg.Server.KeyFile = "certs/coordinator.key"
	cfg.Server.CAFile = "certs/ca.crt"

	data, err := os.ReadFile("config.yaml")
	if err == nil {
		yaml.Unmarshal(data, cfg)
	}

	if cfg.Coordinator.Address != "" {
		cfg.Server.Addr = cfg.Coordinator.Address
	}
	return cfg
}

func findAndChdirToAgentsRoot() {
	dir, err := os.Getwd()
	if err != nil {
		return
	}
	for {
		if fi, err := os.Stat(filepath.Join(dir, "certs")); err == nil && fi.IsDir() {
			_ = os.Chdir(dir)
			return
		}
		parent := filepath.Dir(dir)
		if parent == dir {
			break
		}
		dir = parent
	}
}

func resolveHTTPSURL(raw, fallback string) string {
	addr := strings.TrimSpace(raw)
	if addr == "" {
		addr = fallback
	}
	if strings.HasPrefix(addr, ":") {
		addr = "localhost" + addr
	}
	if !strings.HasPrefix(addr, "http://") && !strings.HasPrefix(addr, "https://") {
		addr = "https://" + addr
	}
	return strings.TrimRight(addr, "/")
}

func newCoordinatorMTLSClient(cfg *models.Config, timeout time.Duration) (*http.Client, error) {
	cert, err := tls.LoadX509KeyPair(cfg.Server.CertFile, cfg.Server.KeyFile)
	if err != nil {
		return nil, err
	}
	caCert, err := os.ReadFile(cfg.Server.CAFile)
	if err != nil {
		return nil, fmt.Errorf("failed to read CA cert %s: %w", cfg.Server.CAFile, err)
	}
	caCertPool := x509.NewCertPool()
	if !caCertPool.AppendCertsFromPEM(caCert) {
		return nil, fmt.Errorf("failed to parse CA cert %s", cfg.Server.CAFile)
	}

	return &http.Client{
		Timeout: timeout,
		Transport: &http.Transport{
			TLSClientConfig: &tls.Config{
				MinVersion:   tls.VersionTLS12,
				Certificates: []tls.Certificate{cert},
				RootCAs:      caCertPool,
			},
		},
	}, nil
}

func resolveAgentURL(cfg *models.Config, failedAgent string) string {
	switch strings.ToLower(strings.TrimSpace(failedAgent)) {
	case "hive_monitor", "hivemonitor":
		return resolveHTTPSURL(cfg.Coordinator.Subagents.HiveMonitor, "localhost:8187")
	case "security", "security_monitor", "jacque":
		return resolveHTTPSURL(cfg.Coordinator.Subagents.Security, "localhost:8185")
	case "coder", "coder_crew", "coder-crew", "codercrew", "development_agent", "dev_agent", "dev":
		return resolveHTTPSURL(cfg.Coordinator.Subagents.CoderCrew, "localhost:8186")
	case "research", "mustafa":
		return resolveHTTPSURL(cfg.Coordinator.Subagents.Research, "localhost:8182")
	case "infrastructure", "andor":
		return resolveHTTPSURL(cfg.Coordinator.Subagents.Infrastructure, "localhost:8184")
	default:
		return ""
	}
}

func postJSONDecode(client *http.Client, url string, payload interface{}, out interface{}) (int, error) {
	var body *bytes.Reader
	if payload != nil {
		data, _ := json.Marshal(payload)
		body = bytes.NewReader(data)
	} else {
		body = bytes.NewReader(nil)
	}
	resp, err := client.Post(url, "application/json", body)
	if err != nil {
		return 0, err
	}
	defer resp.Body.Close()
	if out != nil {
		_ = json.NewDecoder(resp.Body).Decode(out)
	}
	return resp.StatusCode, nil
}

func postJSON(client *http.Client, url string, payload interface{}) (int, error) {
	var body *bytes.Reader
	if payload != nil {
		data, _ := json.Marshal(payload)
		body = bytes.NewReader(data)
	} else {
		body = bytes.NewReader(nil)
	}
	resp, err := client.Post(url, "application/json", body)
	if err != nil {
		return 0, err
	}
	defer resp.Body.Close()
	return resp.StatusCode, nil
}

func main() {
	execPath, err := os.Executable()
	if err == nil {
		execDir := filepath.Dir(execPath)
		if !strings.Contains(execPath, "/tmp/go-build") && !strings.Contains(execPath, "\\Temp\\go-build") {
			_ = os.Chdir(execDir)
		}
	}

	findAndChdirToAgentsRoot()

	cfg := loadConfig()

	// 1. Initialize Repository Access Layer
	// Privacy Policy Sec. 3.B: Default to volatile RAM-only MemoryRepository (zero server disk persistence).
	// Set COORDINATOR_PERSIST_DB=true with a strong SQLCIPHER_KEY (>=16 chars) only when disk persistence is explicitly required.
	var repo repository.ConversationRepository
	if strings.EqualFold(strings.TrimSpace(os.Getenv("COORDINATOR_PERSIST_DB")), "true") {
		var err error
		repo, err = repository.NewSQLiteRepository("coordinator.db")
		if err != nil {
			log.Fatalf("Failed to initialize encrypted conversation repository: %v", err)
		}
		log.Println("Coordinator conversation store: encrypted SQLCipher disk mode (COORDINATOR_PERSIST_DB=true)")
	} else {
		repo = repository.NewMemoryRepository()
		log.Println("Coordinator conversation store: ephemeral RAM-only mode (zero disk persistence)")
	}
	defer repo.Close()

	// 2. Initialize Business Logic Service Layer & core.png Redundancy Manager
	coreService := services.NewCoreService(cfg, repo)
	redMgr := redundancy.NewRedundancyManager()
	coreService.SetRedundancyManager(redMgr)

	// 3. Detect if running in MCP mode (via argument or standard input pipe)
	isMCP := false
	if len(os.Args) > 1 && os.Args[1] == "mcp" {
		isMCP = true
	} else {
		stat, err := os.Stdin.Stat()
		if err != nil || (stat.Mode()&os.ModeCharDevice) == 0 {
			isMCP = true
		}
	}

	if isMCP {
		logFile, err := os.OpenFile("coordinator_mcp.log", os.O_CREATE|os.O_WRONLY|os.O_APPEND, 0666)
		if err == nil {
			log.SetOutput(logFile)
		} else {
			log.SetOutput(os.Stderr)
		}
	}

	if isMCP {
		// In MCP stdio mode (spawned by Hermes), avoid colliding with the systemd Coordinator daemon (:8181)
		// or running a duplicate Queen Oversight loop; serve only the MCP stdio transport.
		log.Println("Starting Nefertiti Coordinator in MCP stdio bridge mode...")
		coreService.RunMCPServer()
	} else {
		// Wire live network remediation hooks & start Queen Oversight Supervisor (core.png)
		wireRedundancyHooksAndSupervisor(cfg, redMgr)
		log.Println("Starting Nefertiti Coordinator A2A REST Service...")
		server := api.NewServer(cfg, coreService)
		if err := server.Start(); err != nil {
			log.Fatalf("A2A REST Server terminated: %v", err)
		}
	}
}

// wireRedundancyHooksAndSupervisor wires Queen's live mTLS remediation hooks
// and starts the continuous core.png Queen Oversight supervisor over:
// - Hive Integrity Monitor (:8187)
// - Security Agent (:8185) — including missed vulnerabilities & agent vulnerability
// - Development Agent / Coder Crew (:8186)
func wireRedundancyHooksAndSupervisor(cfg *models.Config, redMgr *redundancy.RedundancyManager) {
	hiveBase := resolveHTTPSURL(cfg.Coordinator.Subagents.HiveMonitor, "localhost:8187")
	secBase := resolveHTTPSURL(cfg.Coordinator.Subagents.Security, "localhost:8185")
	coderBase := resolveHTTPSURL(cfg.Coordinator.Subagents.CoderCrew, "localhost:8186")

	client, err := newCoordinatorMTLSClient(cfg, 6*time.Second)
	if err != nil {
		log.Printf("Queen Supervisor: TLS cert load failed: %v", err)
		return
	}

	remediationTimeout := 45 * time.Second
	if rawTimeout := strings.TrimSpace(os.Getenv("QUEEN_DEV_FIX_TIMEOUT_SEC")); rawTimeout != "" {
		if sec, pErr := strconv.Atoi(rawTimeout); pErr == nil && sec >= 10 {
			remediationTimeout = time.Duration(sec) * time.Second
		}
	}
	remediationClient, err := newCoordinatorMTLSClient(cfg, remediationTimeout)
	if err != nil {
		log.Printf("Queen Supervisor: Remediation mTLS client init failed: %v", err)
		return
	}

	// Hook 1: Standard Agent Error -> Delegate Fix to Development Agent (Coder Crew /dev/fix)
	devFixHook := func(failedAgent, reason string) error {
		targetURL := resolveAgentURL(cfg, failedAgent)
		log.Printf("👑 Queen -> Dev Agent: Delegating fix for '%s' to %s/dev/fix (target=%s, timeout=%s)", failedAgent, coderBase, targetURL, remediationTimeout)
		var devResp struct {
			Status          string   `json:"status"`
			TargetRecovered bool     `json:"target_recovered"`
			Diagnostics     []string `json:"diagnostics"`
			Error           string   `json:"error"`
		}
		code, err := postJSONDecode(remediationClient, coderBase+"/dev/fix", map[string]string{
			"failed_agent": failedAgent,
			"reason":       reason,
			"target_url":   targetURL,
		}, &devResp)
		if err == nil && code < 400 && devResp.TargetRecovered {
			log.Printf("👑 Dev Agent Fix SUCCEEDED for '%s' (HTTP %d, target_recovered=%v, diagnostics=%v).", failedAgent, code, devResp.TargetRecovered, devResp.Diagnostics)
			return nil
		}

		// Fallback if Coder Crew itself is degraded/unreachable or target recovery failed: Queen directly executes recovery
		log.Printf("👑 Dev Agent fix incomplete/unavailable for '%s' (HTTP %d, recovered=%v, err=%v). Queen attempting direct fallback recovery...", failedAgent, code, devResp.TargetRecovered, err)
		if targetURL != "" {
			rCode, rErr := postJSON(remediationClient, targetURL+"/recover", map[string]string{"healed_by": string(redundancy.RoleQueen)})
			if rErr != nil || rCode >= 400 {
				return fmt.Errorf("fallback recovery for %s failed (HTTP %d, err=%v)", failedAgent, rCode, rErr)
			}
			if okNow, hReason := checkEndpointHealth(remediationClient, targetURL+"/health"); !okNow {
				return fmt.Errorf("target %s still unhealthy after fallback recovery (%s)", failedAgent, hReason)
			}
			_, _ = postJSON(remediationClient, hiveBase+"/processes/resolve", map[string]string{"target_agent": failedAgent})
			return nil
		}
		if err != nil {
			return fmt.Errorf("dev agent fix failed for %s: %w", failedAgent, err)
		}
		return fmt.Errorf("dev agent fix failed for %s (HTTP %d: %s)", failedAgent, code, devResp.Error)
	}

	// Hook 2: Development Agent Error -> Delegate Fix to Queen -> Queen Intervenes & Resolves Dev Error
	queenDevFixHook := func(failedAgent, reason string) error {
		log.Printf("👑 Queen Intervenes & Resolves Dev Error on '%s' (%s) -> POST %s/recover", failedAgent, reason, coderBase)
		code, err := postJSON(remediationClient, coderBase+"/recover", map[string]string{"healed_by": string(redundancy.RoleQueen)})
		if err != nil || code >= 400 {
			// If coder-crew process itself crashed/unreachable, attempt controlled systemd service restart
			log.Printf("👑 Queen: %s/recover failed (HTTP %d, err=%v); attempting controlled systemd restart of nefertiti-subagent-coder.service...", coderBase, code, err)
			if out, rErr := exec.Command("systemctl", "restart", "nefertiti-subagent-coder.service").CombinedOutput(); rErr != nil {
				return fmt.Errorf("queen dev-agent recovery failed (HTTP %d, err=%v; restart failed: %v %s)", code, err, rErr, strings.TrimSpace(string(out)))
			}
			// Wait up to 10s for MCP server startup & mTLS listener bind before declaring unhealthy
			deadline := time.Now().Add(10 * time.Second)
			for time.Now().Before(deadline) {
				time.Sleep(500 * time.Millisecond)
				if okNow, _ := checkEndpointHealth(remediationClient, coderBase+"/health"); okNow {
					break
				}
			}
		}
		if okNow, hReason := checkEndpointHealth(remediationClient, coderBase+"/health"); !okNow {
			return fmt.Errorf("coder_crew still unhealthy after Queen intervention (%s)", hReason)
		}
		_, _ = postJSON(remediationClient, hiveBase+"/processes/resolve", map[string]string{"target_agent": failedAgent})
		log.Printf("👑 Queen resolved Development Agent error on '%s' (HTTP %d).", failedAgent, code)
		return nil
	}

	// Hook 3: Post-fix loop back into Hive Integrity Monitor: Continuous Real-Time System Audit
	reAuditHook := func() error {
		var auditResp struct {
			Passed bool   `json:"passed"`
			Error  string `json:"error"`
		}
		code, err := postJSONDecode(remediationClient, hiveBase+"/audit", nil, &auditResp)
		if err != nil || code >= 400 || !auditResp.Passed {
			return fmt.Errorf("post-fix Hive Monitor re-audit failed (HTTP %d, passed=%v, err=%v, detail=%s)", code, auditResp.Passed, err, auditResp.Error)
		}
		log.Printf("👑 Post-fix re-audit completed on Hive Integrity Monitor (HTTP %d, passed=%v).", code, auditResp.Passed)
		return nil
	}

	// Hook 4: Independent Queen Security Posture Scan (used during Security Takeover & cross-check oversight)
	queenSecurityScanHook := func() (*redundancy.SecurityReport, error) {
		return runIndependentQueenSecurityScan(cfg, client)
	}

	redMgr.Queen.SetRemediationHooks(devFixHook, queenDevFixHook, reAuditHook)
	redMgr.Queen.SetSecurityScanHook(queenSecurityScanHook)

	go func() {
		log.Printf("👑 Queen of the Hive: Starting core.png Oversight Supervisor (Hive=%s, Security=%s, DevAgent=%s)...",
			hiveBase, secBase, coderBase)

		ticker := time.NewTicker(5 * time.Second)
		defer ticker.Stop()
		cycle := 0

		for range ticker.C {
			cycle++
			redMgr.RunSerialized(func() {
				// 1. Poll Hive Integrity Monitor & sync active processes to eliminate split-brain
				hiveOk, hiveReason, _ := checkEndpointHealthDetailed(client, hiveBase+"/health")
				if hiveOk {
					syncRemoteHiveProcesses(client, hiveBase, redMgr)
				}
				// 2. Poll Security Agent (checks BOTH agent health AND missed_vulnerabilities per core.png)
				secOk, secReason, secMissed := checkEndpointHealthDetailed(client, secBase+"/health")
				// 2b. Check externally ingested missed-vulnerability telemetry on Queen's SecMonitor
				if secOk {
					if localSecIssue, localSecReason := redMgr.SecMonitor.HasOversightIssue(); localSecIssue {
						secOk = false
						secReason = localSecReason
						secMissed = redMgr.SecMonitor.GetMissedVulnerabilities()
					}
				}
				// 2c. Every 6 cycles (~30s), run Queen's independent security cross-check to catch blind Security Agent
				if secOk && cycle%6 == 0 {
					if qRep, qErr := queenSecurityScanHook(); qErr == nil && qRep != nil && len(qRep.Findings) > 0 {
						// Verify whether Security Agent has already reported these findings
						secReportedIDs := fetchSecurityAgentFindingIDs(client, secBase)
						for _, f := range qRep.Findings {
							if f.Severity == "CRITICAL" && !secReportedIDs[f.ID] {
								missedDesc := fmt.Sprintf("Queen independent audit detected unreported %s finding: %s (%s)", f.Severity, f.Title, f.Target)
								redMgr.SecMonitor.ReportMissedVulnerability(missedDesc)
								secOk = false
								secReason = missedDesc
								secMissed = append(secMissed, missedDesc)
							}
						}
					}
				}
				// 3. Poll Development Agent (Coder Crew)
				coderOk, coderReason, _ := checkEndpointHealthDetailed(client, coderBase+"/health")

				// Path A: Dual Fault (Hive Monitor AND Security Agent both have issues)
				if !hiveOk && !secOk {
					log.Println("================================================================================")
					log.Printf("🚨 Queen Oversight: DUAL FAULT DETECTED! Hive=(%s), Security=(%s)", hiveReason, secReason)
					log.Println("👑 Queen: Pausing Hive Activity Immediately & Executing Emergency Apex Takeover...")
					redMgr.HiveMonitor.SimulateIssue(hiveReason)
					if len(secMissed) > 0 {
						for _, mv := range secMissed {
							redMgr.SecMonitor.ReportMissedVulnerability(mv)
						}
					} else {
						redMgr.SecMonitor.SimulateIssue(secReason)
					}
					report, takeoverErr := redMgr.Queen.ExecuteEmergencyTakeover()
					// Execute real live recovery calls on both daemons if still unhealthy and VERIFY before resuming
					if okS, _ := checkEndpointHealth(client, secBase+"/health"); !okS {
						_, _ = postJSON(client, secBase+"/recover", map[string]string{"healed_by": string(redundancy.RoleQueen)})
					}
					if okH, _ := checkEndpointHealth(client, hiveBase+"/health"); !okH {
						_, _ = postJSON(client, hiveBase+"/recover", map[string]string{"healed_by": string(redundancy.RoleQueen)})
					}

					secNow, secNowReason := checkEndpointHealth(client, secBase+"/health")
					hiveNow, hiveNowReason := checkEndpointHealth(client, hiveBase+"/health")
					alreadyAudited := (takeoverErr == nil && report != nil && report.Remediation != nil && report.Remediation.ReAudited)
					auditOK := alreadyAudited || (reAuditHook() == nil)
					if secNow && hiveNow && auditOK {
						_ = redMgr.SecMonitor.Recover(redundancy.RoleQueen)
						_ = redMgr.HiveMonitor.Recover(redundancy.RoleQueen)
						redMgr.HiveMonitor.ResumeHive(redundancy.RoleQueen, "Dual fault resolved and re-audited.")
						_, _ = postJSON(client, hiveBase+"/resume", map[string]string{"resumed_by": string(redundancy.RoleQueen), "reason": "Dual fault resolved and re-audited."})
						log.Println("👑 Queen: Both Security Agent and Hive Integrity Monitor verified healthy; Hive resumed.")
					} else {
						log.Printf("🚨 Queen: Dual fault recovery INCOMPLETE (secOk=%v [%s], hiveOk=%v [%s]); keeping Hive PAUSED!",
							secNow, secNowReason, hiveNow, hiveNowReason)
					}
					log.Println("================================================================================")
					return
				}

				// Path B: core.png "Queen Oversight: Problem with Hive Integrity Agent? -> Yes"
				if !hiveOk {
					log.Printf("🚨 Queen Oversight: Problem with Hive Integrity Agent (%s) -> Taking Over Management & Hive Integrity Loop!", hiveReason)
					redMgr.HiveMonitor.SimulateIssue(hiveReason)
					report, takeoverErr := redMgr.Queen.ExecuteHiveIntegrityTakeover(hiveReason)
					didFallbackRecover := false
					if okNow, _ := checkEndpointHealth(client, hiveBase+"/health"); !okNow {
						_, _ = postJSON(client, hiveBase+"/recover", map[string]string{"healed_by": string(redundancy.RoleQueen)})
						didFallbackRecover = true
					}
					alreadyAudited := (!didFallbackRecover && takeoverErr == nil && report != nil && report.Remediation != nil && report.Remediation.ReAudited)
					if okNow, hReason := checkEndpointHealth(client, hiveBase+"/health"); okNow && (alreadyAudited || reAuditHook() == nil) {
						_ = redMgr.HiveMonitor.Recover(redundancy.RoleQueen)
						redMgr.HiveMonitor.ResumeHive(redundancy.RoleQueen, "Hive Integrity Agent recovered & re-audited.")
						_, _ = postJSON(client, hiveBase+"/resume", map[string]string{"resumed_by": string(redundancy.RoleQueen), "reason": "Hive Integrity Agent recovered & re-audited."})
						log.Printf("👑 Queen: Hive Integrity Agent verified healthy & re-audited; Hive resumed.")
					} else {
						log.Printf("🚨 Queen: Hive Integrity Agent still unhealthy (ok=%v, reason=%s, takeoverErr=%v); keeping Hive PAUSED!", okNow, hReason, takeoverErr)
					}
					return
				}

				// Path C: core.png "Queen Oversight: Missed Vulnerability OR Vulnerability in Security Agent? -> Yes"
				if !secOk {
					log.Printf("🚨 Queen Oversight: Missed Vulnerability OR Security Agent Issue (%s) -> Taking Over System Security & Hive Integrity Loop!", secReason)
					_, _ = postJSON(client, hiveBase+"/pause", map[string]string{
						"triggered_by": string(redundancy.RoleQueen),
						"failed_agent": string(redundancy.RoleSecurityMonitor),
						"reason":       secReason,
					})
					if len(secMissed) > 0 {
						for _, mv := range secMissed {
							redMgr.SecMonitor.ReportMissedVulnerability(mv)
						}
					} else {
						redMgr.SecMonitor.SimulateIssue(secReason)
					}
					report, takeoverErr := redMgr.Queen.ExecuteSecurityTakeover(secReason)
					didFallbackRecover := false
					if okNow, _ := checkEndpointHealth(client, secBase+"/health"); !okNow {
						_, _ = postJSON(client, secBase+"/recover", map[string]string{"healed_by": string(redundancy.RoleQueen)})
						didFallbackRecover = true
					}
					alreadyAudited := (!didFallbackRecover && takeoverErr == nil && report != nil && report.Remediation != nil && report.Remediation.ReAudited)
					if okNow, sReason := checkEndpointHealth(client, secBase+"/health"); okNow && (alreadyAudited || reAuditHook() == nil) {
						_ = redMgr.SecMonitor.Recover(redundancy.RoleQueen)
						redMgr.HiveMonitor.ResumeHive(redundancy.RoleQueen, "Security Agent recovered & Hive re-audited.")
						_, _ = postJSON(client, hiveBase+"/resume", map[string]string{"resumed_by": string(redundancy.RoleQueen), "reason": "Security Agent recovered & Hive re-audited."})
						log.Printf("👑 Queen: Security Agent verified healthy & Hive re-audited; Hive resumed.")
					} else {
						log.Printf("🚨 Queen: Security Agent still unhealthy (ok=%v, reason=%s, takeoverErr=%v); keeping Hive PAUSED!", okNow, sReason, takeoverErr)
					}
					return
				}

				// Path D: core.png "Development Agent Error -> Delegate Fix to Queen -> Queen Intervenes & Resolves Dev Error"
				if !coderOk {
					log.Printf("🚨 Queen Oversight: Development Agent Error detected on Coder Crew (%s) -> Pausing Hive & Intervening!", coderReason)
					redMgr.HiveMonitor.PauseHive(redundancy.RoleQueen, "coder_crew", coderReason)
					_, _ = postJSON(client, hiveBase+"/pause", map[string]string{
						"triggered_by": string(redundancy.RoleQueen),
						"failed_agent": "coder_crew",
						"reason":       coderReason,
					})
					rec, remErr := redMgr.Queen.IdentifyFailedAgentAndRemediate("coder_crew", coderReason)
					if remErr == nil && rec != nil && rec.Success && rec.ReAudited {
						if okNow, _ := checkEndpointHealth(client, coderBase+"/health"); okNow {
							redMgr.HiveMonitor.ResumeHive(redundancy.RoleQueen, rec.Summary)
							_, _ = postJSON(client, hiveBase+"/resume", map[string]string{"resumed_by": string(redundancy.RoleQueen), "reason": rec.Summary})
							log.Printf("👑 Queen: Development Agent error resolved, dev process verified, and Hive resumed.")
							return
						}
					}
					log.Printf("🚨 Queen: Development Agent remediation incomplete (err=%v); keeping Hive PAUSED!", remErr)
					return
				}

				// Auto-resume if a prior Queen-initiated fault pause is still active but all components are now healthy & re-audited
				if redMgr.HiveMonitor.IsPaused() {
					ps := redMgr.HiveMonitor.GetPauseState()
					if ps.FailedAgent != "manual" && reAuditHook() == nil {
						redMgr.HiveMonitor.ResumeHive(redundancy.RoleQueen, "All supervised agents verified healthy & Hive Integrity re-audit passed.")
						_, _ = postJSON(client, hiveBase+"/resume", map[string]string{
							"resumed_by": string(redundancy.RoleQueen),
							"reason":     "All supervised agents verified healthy & Hive Integrity re-audit passed.",
						})
						log.Printf("👑 Queen: Previously paused Hive verified healthy & re-audited; Hive resumed automatically.")
					}
				}
			})
		}
	}()
}

// runIndependentQueenSecurityScan performs Queen's independent host & mTLS certificate audit
// so Queen can detect vulnerabilities even if the Security Agent is blind or compromised.
func runIndependentQueenSecurityScan(cfg *models.Config, client *http.Client) (*redundancy.SecurityReport, error) {
	findings := make([]redundancy.SecurityFinding, 0)
	now := time.Now()

	// 1. Check mTLS certificate validity and expiration under certs/
	certMatches, _ := filepath.Glob("certs/*.crt")
	for _, certPath := range certMatches {
		raw, err := os.ReadFile(certPath)
		if err != nil {
			continue
		}
		block, _ := pem.Decode(raw)
		if block == nil {
			continue
		}
		cert, err := x509.ParseCertificate(block.Bytes)
		if err != nil {
			continue
		}
		if now.After(cert.NotAfter) {
			findings = append(findings, redundancy.SecurityFinding{
				ID:          "tls-expired-" + filepath.Base(certPath),
				Severity:    "CRITICAL",
				Category:    "tls",
				Title:       "Expired mTLS Certificate",
				Description: fmt.Sprintf("Certificate %s expired on %s", certPath, cert.NotAfter.Format(time.RFC3339)),
				Target:      certPath,
				Status:      "open",
				DetectedAt:  now,
			})
		}
	}

	// 2. Check private key permissions (must not be world-readable)
	keyMatches, _ := filepath.Glob("certs/*.key")
	for _, keyPath := range keyMatches {
		if fi, err := os.Stat(keyPath); err == nil {
			if fi.Mode().Perm()&0004 != 0 {
				findings = append(findings, redundancy.SecurityFinding{
					ID:          "perm-world-readable-" + filepath.Base(keyPath),
					Severity:    "HIGH",
					Category:    "permissions",
					Title:       "World-Readable Private Key",
					Description: fmt.Sprintf("Private key %s has overly permissive mode %04o", keyPath, fi.Mode().Perm()),
					Target:      keyPath,
					Status:      "open",
					DetectedAt:  now,
				})
			}
		}
	}

	return &redundancy.SecurityReport{
		ScanTime:             now,
		VulnerabilitiesFound: len(findings),
		Findings:             findings,
		VaultIntegrityOk:     true,
		Healthy:              len(findings) == 0,
	}, nil
}

func fetchSecurityAgentFindingIDs(client *http.Client, secBase string) map[string]bool {
	ids := make(map[string]bool)
	resp, err := client.Get(secBase + "/security/findings")
	if err != nil {
		return ids
	}
	defer resp.Body.Close()
	if resp.StatusCode >= 400 {
		return ids
	}
	var payload struct {
		Findings []redundancy.SecurityFinding `json:"findings"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&payload); err == nil {
		for _, f := range payload.Findings {
			ids[f.ID] = true
		}
	}
	return ids
}

func syncRemoteHiveProcesses(client *http.Client, hiveBase string, redMgr *redundancy.RedundancyManager) {
	resp, err := client.Get(hiveBase + "/processes")
	if err != nil {
		return
	}
	defer resp.Body.Close()
	if resp.StatusCode >= 400 {
		return
	}
	var snap struct {
		Processes []redundancy.MonitoredProcess `json:"processes"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&snap); err == nil {
		redMgr.HiveMonitor.SyncProcesses(snap.Processes)
	}
}

func checkEndpointHealth(client *http.Client, url string) (bool, string) {
	ok, reason, _ := checkEndpointHealthDetailed(client, url)
	return ok, reason
}

func checkEndpointHealthDetailed(client *http.Client, url string) (bool, string, []string) {
	resp, err := client.Get(url)
	if err != nil {
		return false, err.Error(), nil
	}
	defer resp.Body.Close()

	var payload struct {
		Status                string   `json:"status"`
		Reason                string   `json:"reason"`
		MissedVulnerabilities []string `json:"missed_vulnerabilities"`
	}
	_ = json.NewDecoder(resp.Body).Decode(&payload)

	if resp.StatusCode >= 400 || payload.Status == "failed" || payload.Status == "degraded" || len(payload.MissedVulnerabilities) > 0 {
		reason := payload.Reason
		if reason == "" && len(payload.MissedVulnerabilities) > 0 {
			reason = "Missed vulnerabilities: " + strings.Join(payload.MissedVulnerabilities, "; ")
		}
		if reason == "" {
			reason = fmt.Sprintf("HTTP %d (status=%s)", resp.StatusCode, payload.Status)
		}
		return false, reason, payload.MissedVulnerabilities
	}
	return true, "", nil
}
