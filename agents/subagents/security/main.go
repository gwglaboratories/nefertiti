package main

import (
	"bytes"
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"encoding/pem"
	"errors"
	"fmt"
	"iter"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2asrv"
	"github.com/grandcat/zeroconf"
	"gopkg.in/yaml.v3"

	"agents/redundancy"
	"agents/subagents/security/api"
	"agents/subagents/security/services"
)

type JacqueExecutor struct {
	Config *Config
	Core   *services.SecurityCore
}

func (e *JacqueExecutor) Execute(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	log.Printf("Jacque: Executing security task %s", execCtx.TaskID)
	return e.Core.Execute(ctx, execCtx)
}

func (e *JacqueExecutor) Cancel(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	return func(yield func(a2a.Event, error) bool) {
		log.Printf("Jacque: Canceling Task ID: %s", execCtx.TaskID)
		msg := a2a.NewMessageForTask(a2a.MessageRoleAgent, execCtx, a2a.NewTextPart(fmt.Sprintf("Jacque: Task %s cancellation confirmed.", execCtx.TaskID)))
		_ = yield(msg, nil)
	}
}

type JacqueCardProducer struct{}

func (p *JacqueCardProducer) ExtendedCard(ctx context.Context, req *a2a.GetExtendedAgentCardRequest) (*a2a.AgentCard, error) {
	return &a2a.AgentCard{
		Name:        "Jacque Security Agent",
		Description: "Specialized agent for cybersecurity, threat analysis, and risk assessment.",
		Capabilities: a2a.AgentCapabilities{
			Streaming:         true,
			ExtendedAgentCard: true,
		},
		Skills: services.GetSkills(),
		SupportedInterfaces: []*a2a.AgentInterface{
			{
				URL:             "https://localhost:8185",
				ProtocolBinding: a2a.TransportProtocolHTTPJSON,
				ProtocolVersion: a2a.Version,
			},
		},
	}, nil
}

type Config struct {
	Coordinator struct {
		Address   string `yaml:"address"`
		Subagents struct {
			Infrastructure string `yaml:"infrastructure"`
			Research       string `yaml:"research"`
			Security       string `yaml:"security"`
			HiveMonitor    string `yaml:"hive_monitor"`
		} `yaml:"subagents"`
	} `yaml:"coordinator"`
	Server struct {
		Addr     string `yaml:"addr"`
		CertFile string `yaml:"cert_file"`
		KeyFile  string `yaml:"key_file"`
		CAFile   string `yaml:"ca_file"`
	} `yaml:"server"`
	Agents struct {
		Coordinator string `yaml:"coordinator"`
	} `yaml:"agents"`
	LLM struct {
		Mode  string `yaml:"mode"`
		Model string `yaml:"model"`
		Local struct {
			URL string `yaml:"url"`
		} `yaml:"local"`
		Cloud struct {
			URL    string `yaml:"url"`
			APIKey string `yaml:"api_key"`
		} `yaml:"cloud"`
		OpenRouter struct {
			URL           string `yaml:"url"`
			APIKey        string `yaml:"api_key"`
			Model         string `yaml:"model"`
			FallbackURL   string `yaml:"fallback_url"`
			FallbackModel string `yaml:"fallback_model"`
		} `yaml:"openrouter"`
	} `yaml:"llm"`
}

func loadDotEnv(filepath string) {
	data, err := os.ReadFile(filepath)
	if err != nil {
		return
	}
	lines := strings.Split(string(data), "\n")
	for _, line := range lines {
		line = strings.TrimSpace(line)
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		parts := strings.SplitN(line, "=", 2)
		if len(parts) == 2 {
			k := strings.TrimSpace(parts[0])
			v := strings.TrimSpace(parts[1])
			if os.Getenv(k) == "" {
				os.Setenv(k, v)
			}
		}
	}
}

func loadConfig() *Config {
	loadDotEnv(".env")
	loadDotEnv("/opt/nefertiti/.env")

	cfg := &Config{}
	cfg.Server.Addr = ":8185" // Default
	cfg.Server.CertFile = "certs/security.crt"
	cfg.Server.KeyFile = "certs/security.key"
	cfg.Server.CAFile = "certs/ca.crt"
	cfg.LLM.Cloud.URL = "https://api.ollama.com"

	data, err := os.ReadFile("config.yaml")
	if err == nil {
		yaml.Unmarshal(data, cfg)
	}

	if cfg.Coordinator.Subagents.Security != "" {
		cfg.Server.Addr = cfg.Coordinator.Subagents.Security
	}

	if cfg.Agents.Coordinator == "" && cfg.Coordinator.Address != "" {
		cfg.Agents.Coordinator = "https://" + strings.TrimPrefix(strings.TrimPrefix(cfg.Coordinator.Address, "https://"), "http://")
	}
	if cfg.Agents.Coordinator == "" {
		cfg.Agents.Coordinator = "https://localhost:8181"
	}

	return cfg
}

func main() {
	fmt.Println("Starting Jacque Security Agent (A2A Protocol & core.png Redundancy Mesh)...")
	cfg := loadConfig()

	var apiKey, apiUrl, model string
	mode := strings.ToLower(cfg.LLM.Mode)

	switch mode {
	case "production", "prod":
		apiKey = cfg.LLM.OpenRouter.APIKey
		if apiKey == "" || strings.HasPrefix(apiKey, "$") {
			apiKey = os.Getenv("OPENROUTER_API_KEY")
		}
		apiUrl = cfg.LLM.OpenRouter.URL
		if apiUrl == "" {
			apiUrl = "https://openrouter.ai/api/v1"
		}
		model = cfg.LLM.OpenRouter.Model
		if model == "" {
			model = "openai/gpt-oss-safeguard-20b"
		}

	case "local":
		apiKey = ""
		apiUrl = cfg.LLM.Local.URL
		if apiUrl == "" {
			apiUrl = "http://localhost:11434"
		}
		model = cfg.LLM.Model
		if model == "" {
			model = "gemma4:e2b"
		}

	default: // "development", "dev", "internal", "testing"
		apiKey = cfg.LLM.Cloud.APIKey
		if apiKey == "" || strings.HasPrefix(apiKey, "$") {
			apiKey = os.Getenv("OLLAMA_API_KEY")
			if apiKey == "" {
				apiKey = os.Getenv("CLOUD_OLLAMA_API_KEY")
			}
		}
		apiUrl = cfg.LLM.Cloud.URL
		if apiUrl == "" {
			apiUrl = "https://api.ollama.com"
		}
		model = cfg.LLM.Model
		if model == "" {
			model = "gemma4:31b"
		}
	}

	// Wire real SecurityMonitorWatchdog from agents/redundancy
	secMonitor := redundancy.NewSecurityMonitorWatchdog(nil, func(inc redundancy.Incident) {
		log.Printf("Jacque Security Alert: [%s] %s", inc.Severity, inc.Description)
	})

	coordAPI := api.NewCoordinatorClient(cfg.Agents.Coordinator, cfg.Server.CertFile, cfg.Server.KeyFile, cfg.Server.CAFile)
	ollamaClient := services.NewOllamaClient(apiKey, apiUrl)
	core := services.NewSecurityCore(ollamaClient, coordAPI, model)

	executor := &JacqueExecutor{Config: cfg, Core: core}
	caps := a2a.AgentCapabilities{
		Streaming:         true,
		ExtendedAgentCard: true,
	}
	requestHandler := a2asrv.NewHandler(executor,
		a2asrv.WithCapabilityChecks(&caps),
		a2asrv.WithExtendedAgentCardProducer(&JacqueCardProducer{}),
	)

	restHandler := a2asrv.NewRESTHandler(requestHandler)

	http.Handle("/extendedAgentCard", restHandler)
	http.Handle("/message:stream", restHandler)

	cardProducer := &JacqueCardProducer{}
	cardHandler := http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		card, err := cardProducer.ExtendedCard(r.Context(), nil)
		if err != nil {
			http.Error(w, err.Error(), http.StatusInternalServerError)
			return
		}
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(card)
	})
	http.Handle("/.well-known/agent-card.json", cardHandler)

	// Health and redundancy endpoints for Queen Oversight ("Missed Vulnerability OR Vulnerability in Security Agent?")
	http.HandleFunc("/health", func(w http.ResponseWriter, r *http.Request) {
		hasIssue, reason := secMonitor.HasOversightIssue()
		status, _ := secMonitor.GetStatus()
		missed := secMonitor.GetMissedVulnerabilities()

		w.Header().Set("Content-Type", "application/json")
		if hasIssue {
			w.WriteHeader(http.StatusServiceUnavailable)
			json.NewEncoder(w).Encode(map[string]interface{}{
				"agent":                  "Jacque Security Agent",
				"status":                 status,
				"reason":                 reason,
				"missed_vulnerabilities": missed,
			})
			return
		}
		json.NewEncoder(w).Encode(map[string]interface{}{
			"agent":                  "Jacque Security Agent",
			"status":                 status,
			"missed_vulnerabilities": missed,
		})
	})

	http.HandleFunc("/heartbeat", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(secMonitor.GetHeartbeat())
	})

	http.HandleFunc("/simulate_failure", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			Reason string `json:"reason"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		if req.Reason == "" {
			req.Reason = "Simulated vulnerability in Security Agent"
		}
		secMonitor.SimulateIssue(req.Reason)
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]string{
			"status": "failed",
			"reason": req.Reason,
		})
	})

	http.HandleFunc("/report_missed_vulnerability", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			Description string `json:"description"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		if req.Description == "" {
			req.Description = "Unpatched CVE missed by Security Agent scan"
		}
		secMonitor.ReportMissedVulnerability(req.Description)
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]interface{}{
			"status":                 "degraded",
			"missed_vulnerabilities": secMonitor.GetMissedVulnerabilities(),
		})
	})

	http.HandleFunc("/recover", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			HealedBy string `json:"healed_by"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		healedBy := redundancy.AgentRole(req.HealedBy)
		if healedBy == "" {
			healedBy = redundancy.RoleQueen
		}
		_ = secMonitor.Recover(healedBy)
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]string{
			"status":    "healthy",
			"healed_by": string(healedBy),
			"message":   fmt.Sprintf("Security Agent recovered by %s", healedBy),
		})
	})

	// Active Vulnerability Scanning, Remediation Delegation & Security Trigger Return Endpoints (core.png)
	secMTLSClient := newSecurityMTLSClient(cfg, 6*time.Second)
	secSelfBase := resolveHTTPSURL(cfg.Server.Addr, "localhost:8185")
	remCfg := loadRemediationConfig(secSelfBase)
	remediationCtrl := newRemediationController(remCfg, secMonitor)
	routaT3URL := remCfg.RoutaT3URL

	secMonitor.SetScanHook(func() (*redundancy.SecurityReport, error) {
		return runSecurityPostureScan(cfg, secMTLSClient)
	})

	http.HandleFunc("/security/status", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		status, reason := secMonitor.GetStatus()
		report := secMonitor.GetLastReport()
		if report == nil {
			report, _ = secMonitor.AuditSecurity()
		}
		json.NewEncoder(w).Encode(map[string]interface{}{
			"agent":                  "Jacque Security Agent",
			"status":                 status,
			"reason":                 reason,
			"missed_vulnerabilities": secMonitor.GetMissedVulnerabilities(),
			"findings":               secMonitor.ListFindings(),
			"last_report":            report,
			"heartbeat":              secMonitor.GetHeartbeat(),
			"routa_remediation_url":  routaT3URL,
			"vault_url":              remCfg.VaultURL,
			"auto_remediate_enabled": remediationCtrl.AutoRemediateEnabled(),
			"remediate_cooldown_sec": int(remCfg.Cooldown.Seconds()),
			"active_cooldowns":       remediationCtrl.ActiveCooldowns(),
		})
	})

	http.HandleFunc("/security/findings", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]interface{}{
			"findings": secMonitor.ListFindings(),
			"report":   secMonitor.GetLastReport(),
		})
	})

	http.HandleFunc("/security/scan", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			AutoRemediate bool `json:"auto_remediate"`
			Force         bool `json:"force"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)

		report, err := secMonitor.AuditSecurity()
		w.Header().Set("Content-Type", "application/json")
		if err != nil {
			w.WriteHeader(http.StatusServiceUnavailable)
			json.NewEncoder(w).Encode(map[string]interface{}{"status": "error", "error": err.Error()})
			return
		}

		delegated := make([]map[string]interface{}, 0)
		if req.AutoRemediate && report != nil {
			delegated = remediationCtrl.AutoRemediateFindings(r.Context(), report.Findings, !req.Force)
		}

		json.NewEncoder(w).Encode(map[string]interface{}{
			"status":    "scanned",
			"report":    report,
			"findings":  secMonitor.ListFindings(),
			"delegated": delegated,
		})
	})

	// core.png: Vulnerability Found? (Yes) -> Delegate Vulnerability Remediation -> Vault -> Delegate Goal to Routa
	http.HandleFunc("/security/remediate", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			FindingID   string `json:"finding_id"`
			Severity    string `json:"severity"`
			Category    string `json:"category"`
			Title       string `json:"title"`
			Description string `json:"description"`
			Target      string `json:"target"`
		}
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			http.Error(w, "invalid remediation payload", http.StatusBadRequest)
			return
		}

		var targetFinding redundancy.SecurityFinding
		found := false
		if req.FindingID != "" {
			for _, f := range secMonitor.ListFindings() {
				if f.ID == req.FindingID {
					targetFinding = f
					found = true
					break
				}
			}
		}
		if !found {
			if req.Severity == "" {
				req.Severity = "HIGH"
			}
			if req.Category == "" {
				req.Category = "security"
			}
			if req.Title == "" {
				req.Title = "Detected Security Vulnerability"
			}
			targetFinding = secMonitor.RecordFinding(redundancy.SecurityFinding{
				ID:          req.FindingID,
				Severity:    req.Severity,
				Category:    req.Category,
				Title:       req.Title,
				Description: req.Description,
				Target:      req.Target,
				Status:      "open",
			})
		}

		entry, err := remediationCtrl.DelegateFinding(r.Context(), targetFinding, false)
		w.Header().Set("Content-Type", "application/json")
		if err != nil {
			if errors.Is(err, errVaultPrecheckFailed) {
				w.WriteHeader(http.StatusServiceUnavailable)
			} else {
				w.WriteHeader(http.StatusBadGateway)
			}
			json.NewEncoder(w).Encode(map[string]interface{}{
				"status":         "delegation_failed",
				"finding_id":     targetFinding.ID,
				"vault_verified": entry["vault_verified"],
				"error":          err.Error(),
			})
			return
		}
		json.NewEncoder(w).Encode(map[string]interface{}{
			"status":         "delegated",
			"finding_id":     targetFinding.ID,
			"task_id":        entry["task_id"],
			"vault_verified": entry["vault_verified"],
			"summary":        entry["summary"],
		})
	})

	// core.png: All Tasks Completed Successfully -> Trigger Source? (Security Trigger) -> Return Result to Network Security Agent
	http.HandleFunc("/security/remediation_result", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			FindingID     string `json:"finding_id"`
			TaskID        string `json:"task_id"`
			Status        string `json:"status"`
			FinalResponse string `json:"final_response"`
		}
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			http.Error(w, "invalid remediation_result payload", http.StatusBadRequest)
			return
		}
		secMonitor.MarkFindingRemediated(req.FindingID, req.TaskID, req.FinalResponse)
		log.Printf("Jacque Security Agent: Received Security Trigger remediation result for finding=%s task=%s (status=%s)",
			req.FindingID, req.TaskID, req.Status)
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]interface{}{
			"status":     "recorded",
			"finding_id": req.FindingID,
			"task_id":    req.TaskID,
		})
	})

	// Periodic active vulnerability scan loop (runs every 60s).
	// When SECURITY_AUTO_REMEDIATE=true, automatically dispatches open CRITICAL/HIGH findings
	// through the Vault pre-check & per-finding cooldown gate to Routa.
	go func() {
		triggerBgAutoRemediate := func(rep *redundancy.SecurityReport) {
			if rep == nil || rep.VulnerabilitiesFound == 0 || !remediationCtrl.AutoRemediateEnabled() {
				return
			}
			findingsCopy := append([]redundancy.SecurityFinding(nil), rep.Findings...)
			go func() {
				ctx, cancel := context.WithTimeout(context.Background(), 130*time.Second)
				defer cancel()
				remediationCtrl.AutoRemediateFindings(ctx, findingsCopy, true)
			}()
		}

		// Initial posture scan shortly after startup
		time.Sleep(3 * time.Second)
		if rep, err := secMonitor.AuditSecurity(); err == nil && rep != nil {
			log.Printf("Jacque Active Scanner: Initial scan complete (vulnerabilities=%d, healthy=%v, auto_remediate=%v, cooldown=%ds)",
				rep.VulnerabilitiesFound, rep.Healthy, remediationCtrl.AutoRemediateEnabled(), int(remCfg.Cooldown.Seconds()))
			triggerBgAutoRemediate(rep)
		}
		ticker := time.NewTicker(60 * time.Second)
		defer ticker.Stop()
		for range ticker.C {
			if rep, err := secMonitor.AuditSecurity(); err == nil && rep != nil && rep.VulnerabilitiesFound > 0 {
				log.Printf("Jacque Active Scanner: Detected %d active security findings (auto_remediate=%v).",
					rep.VulnerabilitiesFound, remediationCtrl.AutoRemediateEnabled())
				triggerBgAutoRemediate(rep)
			}
		}
	}()

	http.Handle("/", restHandler)

	mDNSInstance := "Jacque Security Agent"
	mDNSService := "_a2a._tcp"
	mDNSDomain := "local."
	mDNSPort := 8185
	if portStr := strings.TrimPrefix(cfg.Server.Addr, "localhost:"); portStr != cfg.Server.Addr {
		fmt.Sscanf(portStr, "%d", &mDNSPort)
	} else if portStr := strings.TrimPrefix(cfg.Server.Addr, ":"); portStr != cfg.Server.Addr {
		fmt.Sscanf(portStr, "%d", &mDNSPort)
	}

	mdnsServer, err := zeroconf.Register(mDNSInstance, mDNSService, mDNSDomain, mDNSPort, []string{"version=2.0", "type=worker"}, nil)
	if err != nil {
		log.Printf("Failed to start mDNS advertiser: %v", err)
	} else {
		defer mdnsServer.Shutdown()
		log.Printf("mDNS service registered: %s (%s) on port %d", mDNSInstance, mDNSService, mDNSPort)
	}

	caCert, err := os.ReadFile(cfg.Server.CAFile)
	if err != nil {
		log.Fatalf("Failed to read CA cert: %v", err)
	}
	caCertPool := x509.NewCertPool()
	caCertPool.AppendCertsFromPEM(caCert)

	tlsConfig := &tls.Config{
		ClientAuth: tls.RequireAndVerifyClientCert,
		ClientCAs:  caCertPool,
	}

	// Start peer watchdog loop for Hive Monitor (reports to Queen first per core.png, peer-heals only if Queen unreachable)
	startHiveWatchdog(cfg, secMonitor)

	log.Printf("Jacque Security Agent listening on https://%s", cfg.Server.Addr)

	server := &http.Server{
		Addr:      cfg.Server.Addr,
		TLSConfig: tlsConfig,
	}

	if err := server.ListenAndServeTLS(cfg.Server.CertFile, cfg.Server.KeyFile); err != nil {
		log.Fatalf("Critical Error: Start Jacque server failed: %v", err)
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

func newSecurityMTLSClient(cfg *Config, timeout time.Duration) *http.Client {
	cert, err := tls.LoadX509KeyPair(cfg.Server.CertFile, cfg.Server.KeyFile)
	if err != nil {
		return &http.Client{Timeout: timeout}
	}
	caCert, err := os.ReadFile(cfg.Server.CAFile)
	if err != nil {
		return &http.Client{Timeout: timeout}
	}
	caCertPool := x509.NewCertPool()
	if !caCertPool.AppendCertsFromPEM(caCert) {
		return &http.Client{Timeout: timeout}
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
	}
}

// runSecurityPostureScan performs real host & mesh vulnerability checks:
// 1. mTLS certificate validity and upcoming expiry (<14 days)
// 2. Private key & .env file permissions (world-readable detection)
// 3. Mesh agent mTLS reachability & health
// 4. Vaultwarden endpoint reachability (VaultIntegrityOk)
func runSecurityPostureScan(cfg *Config, mtlsClient *http.Client) (*redundancy.SecurityReport, error) {
	now := time.Now()
	findings := make([]redundancy.SecurityFinding, 0)
	anomalies := make([]string, 0)

	// 1. Inspect mTLS certificates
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
				Description: fmt.Sprintf("Certificate %s expired at %s", certPath, cert.NotAfter.Format(time.RFC3339)),
				Target:      certPath,
				Status:      "open",
				DetectedAt:  now,
			})
		} else if cert.NotAfter.Sub(now) < 14*24*time.Hour {
			findings = append(findings, redundancy.SecurityFinding{
				ID:          "tls-expiring-" + filepath.Base(certPath),
				Severity:    "MEDIUM",
				Category:    "tls",
				Title:       "Expiring mTLS Certificate",
				Description: fmt.Sprintf("Certificate %s expires soon (%s)", certPath, cert.NotAfter.Format(time.RFC3339)),
				Target:      certPath,
				Status:      "open",
				DetectedAt:  now,
			})
		}
	}

	// 2. Inspect sensitive key/env permissions
	keyMatches, _ := filepath.Glob("certs/*.key")
	for _, keyPath := range keyMatches {
		if fi, err := os.Stat(keyPath); err == nil && fi.Mode().Perm()&0004 != 0 {
			findings = append(findings, redundancy.SecurityFinding{
				ID:          "perm-world-readable-" + filepath.Base(keyPath),
				Severity:    "HIGH",
				Category:    "permissions",
				Title:       "World-Readable Private Key",
				Description: fmt.Sprintf("Private key %s has overly permissive mode %04o; should be 0600", keyPath, fi.Mode().Perm()),
				Target:      keyPath,
				Status:      "open",
				DetectedAt:  now,
			})
		}
	}

	// 3. Check peer mTLS mesh health
	peers := map[string]string{
		"coordinator":    resolveHTTPSURL(cfg.Agents.Coordinator, "localhost:8181") + "/redundancy/status",
		"hive_monitor":   resolveHTTPSURL(cfg.Coordinator.Subagents.HiveMonitor, "localhost:8187") + "/health",
		"research":       resolveHTTPSURL(cfg.Coordinator.Subagents.Research, "localhost:8182") + "/health",
		"infrastructure": resolveHTTPSURL(cfg.Coordinator.Subagents.Infrastructure, "localhost:8184") + "/health",
	}
	for name, url := range peers {
		resp, err := mtlsClient.Get(url)
		if err != nil {
			anomalies = append(anomalies, fmt.Sprintf("%s unreachable: %v", name, err))
			findings = append(findings, redundancy.SecurityFinding{
				ID:          "mesh-unreachable-" + name,
				Severity:    "HIGH",
				Category:    "mesh",
				Title:       fmt.Sprintf("Mesh Service Unreachable (%s)", name),
				Description: fmt.Sprintf("mTLS health probe to %s failed: %v", url, err),
				Target:      url,
				Status:      "open",
				DetectedAt:  now,
			})
			continue
		}
		statusCode := resp.StatusCode
		resp.Body.Close()
		if statusCode >= 400 {
			anomalies = append(anomalies, fmt.Sprintf("%s returned HTTP %d", name, statusCode))
		}
	}

	// 4. Vaultwarden integrity check
	vaultURL := strings.TrimRight(os.Getenv("VAULTWARDEN_URL"), "/")
	if vaultURL == "" {
		vaultURL = "http://127.0.0.1:8085"
	}
	vaultOK := false
	plainClient := &http.Client{Timeout: 3 * time.Second}
	if vResp, vErr := plainClient.Get(vaultURL + "/alive"); vErr == nil {
		vaultOK = vResp.StatusCode < 500
		vResp.Body.Close()
	} else if vResp2, vErr2 := plainClient.Get(vaultURL); vErr2 == nil {
		vaultOK = vResp2.StatusCode < 500
		vResp2.Body.Close()
	}
	if !vaultOK {
		findings = append(findings, redundancy.SecurityFinding{
			ID:          "vault-unreachable",
			Severity:    "HIGH",
			Category:    "service",
			Title:       "Vaultwarden Service Unreachable",
			Description: fmt.Sprintf("Credential vault at %s did not respond to health probe", vaultURL),
			Target:      vaultURL,
			Status:      "open",
			DetectedAt:  now,
		})
	}

	return &redundancy.SecurityReport{
		ScanTime:             now,
		VulnerabilitiesFound: len(findings),
		Findings:             findings,
		VaultIntegrityOk:     vaultOK,
		NetworkAnomalies:     anomalies,
		Healthy:              len(findings) == 0 && vaultOK,
	}, nil
}

// startHiveWatchdog provides defense-in-depth observation over Hive Monitor.
// Per core.png, Queen Oversight owns Hive Integrity Agent takeover & pause, so Jacque alerts Queen first
// and only executes direct peer /recover if Queen itself is unreachable.
func startHiveWatchdog(cfg *Config, secMonitor *redundancy.SecurityMonitorWatchdog) {
	hiveAddr := resolveHTTPSURL(cfg.Coordinator.Subagents.HiveMonitor, "localhost:8187")
	coordAddr := resolveHTTPSURL(cfg.Agents.Coordinator, "localhost:8181")

	go func() {
		log.Printf("Jacque Watchdog: Initializing peer observation loop for Hive Monitor (%s) -> Queen (%s)...", hiveAddr, coordAddr)

		cert, err := tls.LoadX509KeyPair(cfg.Server.CertFile, cfg.Server.KeyFile)
		if err != nil {
			log.Printf("Jacque Watchdog: Failed to load TLS cert: %v", err)
			return
		}
		caCert, err := os.ReadFile(cfg.Server.CAFile)
		if err != nil {
			log.Printf("Jacque Watchdog: Failed to load CA cert %s: %v", cfg.Server.CAFile, err)
			return
		}
		caCertPool := x509.NewCertPool()
		if !caCertPool.AppendCertsFromPEM(caCert) {
			log.Printf("Jacque Watchdog: Failed to parse CA cert %s", cfg.Server.CAFile)
			return
		}

		client := &http.Client{
			Timeout: 4 * time.Second,
			Transport: &http.Transport{
				TLSClientConfig: &tls.Config{
					MinVersion:   tls.VersionTLS12,
					Certificates: []tls.Certificate{cert},
					RootCAs:      caCertPool,
				},
			},
		}

		consecutiveFails := 0
		ticker := time.NewTicker(5 * time.Second)
		defer ticker.Stop()

		for range ticker.C {
			if hasIssue, _ := secMonitor.HasOversightIssue(); hasIssue {
				log.Printf("Jacque Watchdog: Security Agent itself has an active vulnerability/issue. Yielding to Queen Oversight.")
				continue
			}

			resp, err := client.Get(hiveAddr + "/health")
			if err != nil || resp.StatusCode >= 400 {
				consecutiveFails++
				statusStr := "unreachable"
				if resp != nil {
					statusStr = fmt.Sprintf("status %d", resp.StatusCode)
					resp.Body.Close()
				}
				log.Printf("Jacque Watchdog: WARNING - Hive Monitor check failed (%s, consecutive: %d)", statusStr, consecutiveFails)

				if consecutiveFails >= 2 {
					// Escalate to Queen Oversight first (conforms to core.png)
					payload, _ := json.Marshal(map[string]string{
						"source":       string(redundancy.RoleSecurityMonitor),
						"failed_agent": string(redundancy.RoleHiveMonitor),
						"reason":       fmt.Sprintf("Hive Monitor health check failed (%s)", statusStr),
					})
					qResp, qErr := client.Post(coordAddr+"/redundancy/incident", "application/json", bytes.NewReader(payload))
					if qErr == nil && qResp.StatusCode < 400 {
						qResp.Body.Close()
						log.Printf("Jacque Watchdog: Escalated Hive Monitor fault to Queen Oversight (HTTP %d).", qResp.StatusCode)
						consecutiveFails = 0
					} else {
						if qResp != nil {
							qResp.Body.Close()
						}
						// Fallback peer recovery ONLY when Queen is unreachable
						log.Printf("Jacque Watchdog: Queen unreachable (%v). Executing fallback peer recovery on Hive Monitor...", qErr)
						recBody, _ := json.Marshal(map[string]string{"healed_by": string(redundancy.RoleSecurityMonitor)})
						recResp, recErr := client.Post(hiveAddr+"/recover", "application/json", bytes.NewReader(recBody))
						if recErr == nil && recResp.StatusCode < 400 {
							recResp.Body.Close()
							log.Printf("Jacque Watchdog: Fallback peer recovery succeeded for Hive Monitor.")
							consecutiveFails = 0
						} else {
							log.Printf("Jacque Watchdog: Fallback recovery failed (%v).", recErr)
						}
					}
				}
			} else {
				if consecutiveFails > 0 {
					log.Printf("Jacque Watchdog: Hive Monitor status returned to healthy.")
				}
				consecutiveFails = 0
				resp.Body.Close()
			}
		}
	}()
}
