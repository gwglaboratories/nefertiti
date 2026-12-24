package main

import (
	"bytes"
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"fmt"
	"iter"
	"log"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"time"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2asrv"
	"github.com/grandcat/zeroconf"
	"gopkg.in/yaml.v3"

	"agents/redundancy"
	"agents/subagents/hivemonitor/services"
)

type Config struct {
	Coordinator struct {
		Address   string `yaml:"address"`
		Subagents struct {
			HiveMonitor string `yaml:"hive_monitor"`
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
}

type HiveMonitorExecutor struct {
	Config *Config
	Core   *services.HiveMonitorCore
}

func (e *HiveMonitorExecutor) Execute(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	log.Printf("HiveMonitor: Executing integrity audit task %s", execCtx.TaskID)
	return e.Core.Execute(ctx, execCtx)
}

func (e *HiveMonitorExecutor) Cancel(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	return func(yield func(a2a.Event, error) bool) {
		log.Printf("HiveMonitor: Canceling Task ID: %s", execCtx.TaskID)
		msg := a2a.NewMessageForTask(a2a.MessageRoleAgent, execCtx, a2a.NewTextPart(fmt.Sprintf("HiveMonitor: Task %s cancellation confirmed.", execCtx.TaskID)))
		_ = yield(msg, nil)
	}
}

type HiveMonitorCardProducer struct{}

func (p *HiveMonitorCardProducer) ExtendedCard(ctx context.Context, req *a2a.GetExtendedAgentCardRequest) (*a2a.AgentCard, error) {
	return &a2a.AgentCard{
		Name:        "Hive Integrity Monitor",
		Description: "Ensures all processes in the hive execute as intended; continuous real-time system audit with immediate pause and Queen oversight.",
		Capabilities: a2a.AgentCapabilities{
			Streaming:         true,
			ExtendedAgentCard: true,
		},
		Skills: services.GetSkills(),
		SupportedInterfaces: []*a2a.AgentInterface{
			{
				URL:             "https://localhost:8187",
				ProtocolBinding: a2a.TransportProtocolHTTPJSON,
				ProtocolVersion: a2a.Version,
			},
		},
	}, nil
}

func loadConfig() *Config {
	cfg := &Config{}
	cfg.Server.Addr = ":8187"
	cfg.Server.CertFile = "certs/security.crt"
	cfg.Server.KeyFile = "certs/security.key"
	cfg.Server.CAFile = "certs/ca.crt"

	data, err := os.ReadFile("config.yaml")
	if err == nil {
		yaml.Unmarshal(data, cfg)
	}

	if cfg.Coordinator.Subagents.HiveMonitor != "" {
		cfg.Server.Addr = cfg.Coordinator.Subagents.HiveMonitor
	}
	if cfg.Agents.Coordinator == "" && cfg.Coordinator.Address != "" {
		cfg.Agents.Coordinator = "https://" + strings.TrimPrefix(strings.TrimPrefix(cfg.Coordinator.Address, "https://"), "http://")
	}
	if cfg.Agents.Coordinator == "" {
		cfg.Agents.Coordinator = "https://localhost:8181"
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

func newMTLSClient(cfg *Config, timeout time.Duration) *http.Client {
	cert, err := tls.LoadX509KeyPair(cfg.Server.CertFile, cfg.Server.KeyFile)
	if err != nil {
		log.Printf("HiveMonitor: Failed to load mTLS client cert: %v", err)
		return &http.Client{Timeout: timeout}
	}
	caCert, err := os.ReadFile(cfg.Server.CAFile)
	if err != nil {
		log.Printf("HiveMonitor: Failed to load CA cert %s: %v", cfg.Server.CAFile, err)
		return &http.Client{Timeout: timeout}
	}
	caCertPool := x509.NewCertPool()
	if !caCertPool.AppendCertsFromPEM(caCert) {
		log.Printf("HiveMonitor: Failed to parse CA cert %s", cfg.Server.CAFile)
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

// notifyQueenIncident reports a detected process malfunction/stall to Queen (Coordinator)
// so Queen immediately triggers core.png's Pause Hive Activity -> Identify Failed Agent -> Fix flow.
func notifyQueenIncident(client *http.Client, coordURL, failedAgent, processID, reason string) {
	payload := map[string]string{
		"source":       string(redundancy.RoleHiveMonitor),
		"failed_agent": failedAgent,
		"process_id":   processID,
		"reason":       reason,
	}
	body, _ := json.Marshal(payload)
	resp, err := client.Post(strings.TrimRight(coordURL, "/")+"/redundancy/incident", "application/json", bytes.NewReader(body))
	if err != nil {
		log.Printf("HiveMonitor: Failed to report incident to Queen (%s): %v", coordURL, err)
		return
	}
	defer resp.Body.Close()
	log.Printf("HiveMonitor: Reported malfunction of '%s' (task=%s) to Queen (HTTP %d).", failedAgent, processID, resp.StatusCode)
}

func main() {
	fmt.Println("Starting Hive Integrity Monitor Agent (A2A Protocol & core.png Redundancy Mesh)...")
	findAndChdirToAgentsRoot()
	cfg := loadConfig()

	engine := redundancy.NewHiveMonitor(func(inc redundancy.Incident) {
		log.Printf("HiveMonitor Alert: [%s] %s", inc.Severity, inc.Description)
	})

	stallSec := 60
	if raw := strings.TrimSpace(os.Getenv("HIVE_STALL_TIMEOUT_SEC")); raw != "" {
		if parsed, err := strconv.Atoi(raw); err == nil && parsed > 0 {
			stallSec = parsed
		}
	}
	engine.SetStallTimeout(time.Duration(stallSec) * time.Second)

	core := services.NewHiveMonitorCore(engine)
	executor := &HiveMonitorExecutor{Config: cfg, Core: core}
	mtlsClient := newMTLSClient(cfg, 10*time.Second)
	parityAuditor := services.NewDefaultParityAuditor()

	// Start Continuous Real-Time System Audit Loop (core.png & readme.md: including Queen integrity)
	auditCtx, auditCancel := context.WithCancel(context.Background())
	defer auditCancel()
	engine.StartContinuousAudit(auditCtx, 5*time.Second, func(res redundancy.AuditResult) {
		log.Printf("HiveMonitor Continuous Audit: ERROR OR MALFUNCTION DETECTED on agent=%s task=%s: %s",
			res.TargetAgent, res.ProcessID, res.Reason)
		engine.PauseHive(redundancy.RoleHiveMonitor, res.TargetAgent, res.Reason)
		go notifyQueenIncident(mtlsClient, cfg.Agents.Coordinator, res.TargetAgent, res.ProcessID, res.Reason)
	})

	queenAuditIntervalSec := 10
	if raw := strings.TrimSpace(os.Getenv("QUEEN_AUDIT_INTERVAL_SEC")); raw != "" {
		if parsed, err := strconv.Atoi(raw); err == nil && parsed > 0 {
			queenAuditIntervalSec = parsed
		}
	}
	queenFailThreshold := 3
	if raw := strings.TrimSpace(os.Getenv("QUEEN_AUDIT_FAILURE_THRESHOLD")); raw != "" {
		if parsed, err := strconv.Atoi(raw); err == nil && parsed > 0 {
			queenFailThreshold = parsed
		}
	}
	queenAutoRestart := strings.ToLower(strings.TrimSpace(os.Getenv("QUEEN_AUTO_RESTART"))) != "false"
	var queenRecoverFn services.QueenRecoveryFunc
	if queenAutoRestart {
		queenRecoverFn = func(ctx context.Context, reason string) error {
			out, err := exec.CommandContext(ctx, "systemctl", "restart", "nefertiti-coordinator.service").CombinedOutput()
			if err != nil {
				return fmt.Errorf("systemctl restart nefertiti-coordinator.service failed: %w (%s)", err, strings.TrimSpace(string(out)))
			}
			return nil
		}
	}
	queenWatcher := services.NewQueenIntegrityWatcher(
		cfg.Agents.Coordinator,
		mtlsClient,
		engine,
		queenFailThreshold,
		60*time.Second,
		queenRecoverFn,
		func(inc redundancy.Incident) {
			log.Printf("HiveMonitor Queen Integrity Alert: [%s] %s", inc.Severity, inc.Description)
		},
	)
	core.SetQueenWatcher(queenWatcher)
	queenWatcher.Start(auditCtx, time.Duration(queenAuditIntervalSec)*time.Second)
	log.Printf("HiveMonitor: Queen integrity audit loop started (interval=%ds, threshold=%d, auto_restart=%v, coordinator=%s)",
		queenAuditIntervalSec, queenFailThreshold, queenAutoRestart, cfg.Agents.Coordinator)
	go func() {
		pruneTicker := time.NewTicker(10 * time.Minute)
		defer pruneTicker.Stop()
		for {
			select {
			case <-auditCtx.Done():
				return
			case <-pruneTicker.C:
				if n := engine.PruneOldProcesses(1 * time.Hour); n > 0 {
					log.Printf("HiveMonitor: Pruned %d expired terminal process records.", n)
				}
			}
		}
	}()
	log.Printf("HiveMonitor: Continuous real-time system audit loop started (interval=5s, stall_timeout=%ds, coordinator=%s)", stallSec, cfg.Agents.Coordinator)

	caps := a2a.AgentCapabilities{
		Streaming:         true,
		ExtendedAgentCard: true,
	}
	cardProducer := &HiveMonitorCardProducer{}
	requestHandler := a2asrv.NewHandler(executor,
		a2asrv.WithCapabilityChecks(&caps),
		a2asrv.WithExtendedAgentCardProducer(cardProducer),
	)

	restHandler := a2asrv.NewRESTHandler(requestHandler)

	http.Handle("/extendedAgentCard", restHandler)
	http.Handle("/message:stream", restHandler)

	// Health and redundancy endpoints
	http.HandleFunc("/health", func(w http.ResponseWriter, r *http.Request) {
		status, reason := engine.GetStatus()
		queenSnap := queenWatcher.Snapshot()
		w.Header().Set("Content-Type", "application/json")
		if status == redundancy.StatusFailed {
			w.WriteHeader(http.StatusServiceUnavailable)
		} else {
			w.WriteHeader(http.StatusOK)
		}
		json.NewEncoder(w).Encode(map[string]interface{}{
			"status":          status,
			"reason":          reason,
			"hive_paused":     engine.IsPaused(),
			"queen_healthy":   queenSnap.Healthy,
			"queen_integrity": queenSnap,
		})
	})

	http.HandleFunc("/queen/integrity", func(w http.ResponseWriter, r *http.Request) {
		var snap services.QueenIntegritySnapshot
		if strings.EqualFold(r.URL.Query().Get("probe"), "true") {
			snap = queenWatcher.ProbeOnce(r.Context())
		} else {
			snap = queenWatcher.Snapshot()
		}
		w.Header().Set("Content-Type", "application/json")
		if snap.Status == "failed" {
			w.WriteHeader(http.StatusServiceUnavailable)
		}
		json.NewEncoder(w).Encode(snap)
	})

	http.HandleFunc("/heartbeat", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(engine.GetHeartbeat())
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
		err := engine.Recover(healedBy)
		w.Header().Set("Content-Type", "application/json")
		if err != nil {
			http.Error(w, err.Error(), http.StatusInternalServerError)
			return
		}
		if engine.IsPaused() {
			engine.ResumeHive(healedBy, "Hive Integrity Monitor recovered and resumed.")
		}
		json.NewEncoder(w).Encode(map[string]string{
			"status":    "recovered",
			"healed_by": string(healedBy),
			"message":   fmt.Sprintf("Hive Monitor restored by %s", healedBy),
		})
	})

	http.HandleFunc("/simulate_failure", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			Reason string `json:"reason"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		if req.Reason == "" {
			req.Reason = "Simulated Hive Integrity Monitor malfunction"
		}
		engine.SimulateIssue(req.Reason)
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]string{
			"status": "failed",
			"reason": req.Reason,
		})
	})

	// Real-time Process Tracking & Audit Endpoints (called by Coordinator, Routa T3 Gateway, Dev Agent)
	http.HandleFunc("/processes", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		hb := engine.GetHeartbeat()
		json.NewEncoder(w).Encode(map[string]interface{}{
			"processes":       engine.ListProcesses(),
			"pause_state":     engine.GetPauseState(),
			"metrics":         hb.Metrics,
			"queen_integrity": queenWatcher.Snapshot(),
		})
	})

	http.HandleFunc("/processes/register", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			ID              string                   `json:"id"`
			Name            string                   `json:"name"`
			TargetAgent     string                   `json:"target_agent"`
			TriggerSource   redundancy.TriggerSource `json:"trigger_source"`
			StallTimeoutSec int                      `json:"stall_timeout_sec"`
			MaxDurationSec  int                      `json:"max_duration_sec"`
		}
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil || req.ID == "" {
			http.Error(w, "invalid process registration payload (id required)", http.StatusBadRequest)
			return
		}
		if req.Name == "" {
			req.Name = "Agent Task"
		}
		if req.TargetAgent == "" {
			req.TargetAgent = "unknown"
		}
		engine.RegisterProcessWithOptions(
			req.ID,
			req.Name,
			req.TargetAgent,
			req.TriggerSource,
			time.Duration(req.StallTimeoutSec)*time.Second,
			time.Duration(req.MaxDurationSec)*time.Second,
		)
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]string{"status": "registered", "id": req.ID})
	})

	http.HandleFunc("/processes/heartbeat", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			ID       string                 `json:"id"`
			Metadata map[string]interface{} `json:"metadata"`
		}
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil || req.ID == "" {
			http.Error(w, "invalid heartbeat payload", http.StatusBadRequest)
			return
		}
		if err := engine.RecordProcessHeartbeat(req.ID, req.Metadata); err != nil {
			http.Error(w, err.Error(), http.StatusNotFound)
			return
		}
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]string{"status": "ok", "id": req.ID})
	})

	http.HandleFunc("/processes/complete", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			ID string `json:"id"`
		}
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil || req.ID == "" {
			http.Error(w, "invalid complete payload", http.StatusBadRequest)
			return
		}
		engine.CompleteProcess(req.ID)
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]string{"status": "completed", "id": req.ID})
	})

	http.HandleFunc("/processes/error", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			ID          string `json:"id"`
			TargetAgent string `json:"target_agent"`
			Error       string `json:"error"`
		}
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil || req.ID == "" {
			http.Error(w, "invalid error report payload", http.StatusBadRequest)
			return
		}
		res := engine.ReportProcessError(req.ID, req.TargetAgent, req.Error)
		// Immediately isolate so StartContinuousAudit does not double-trigger Queen incident
		engine.MarkIsolated(req.ID)
		engine.PauseHive(redundancy.RoleHiveMonitor, res.TargetAgent, res.Reason)
		go notifyQueenIncident(mtlsClient, cfg.Agents.Coordinator, res.TargetAgent, res.ProcessID, res.Reason)

		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]interface{}{
			"status":       "error_reported",
			"hive_paused":  true,
			"audit_result": res,
		})
	})

	http.HandleFunc("/processes/resolve", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			TargetAgent string `json:"target_agent"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		resolved := engine.ResolveAgentProcesses(req.TargetAgent)
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]interface{}{
			"status":         "resolved",
			"target_agent":   req.TargetAgent,
			"resolved_count": resolved,
		})
	})

	http.HandleFunc("/pause", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			TriggeredBy string `json:"triggered_by"`
			FailedAgent string `json:"failed_agent"`
			Reason      string `json:"reason"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		by := redundancy.AgentRole(req.TriggeredBy)
		if by == "" {
			by = redundancy.RoleQueen
		}
		ps := engine.PauseHive(by, req.FailedAgent, req.Reason)
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(ps)
	})

	http.HandleFunc("/resume", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			ResumedBy string `json:"resumed_by"`
			Reason    string `json:"reason"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		by := redundancy.AgentRole(req.ResumedBy)
		if by == "" {
			by = redundancy.RoleQueen
		}
		ps := engine.ResumeHive(by, req.Reason)
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(ps)
	})

	http.HandleFunc("/audit", func(w http.ResponseWriter, r *http.Request) {
		results, err := engine.AuditProcesses()
		w.Header().Set("Content-Type", "application/json")
		if err != nil {
			w.WriteHeader(http.StatusServiceUnavailable)
			json.NewEncoder(w).Encode(map[string]interface{}{
				"status": "failed",
				"error":  err.Error(),
			})
			return
		}
		passedAll := !engine.HasUnresolvedFailures()
		for _, res := range results {
			if !res.Passed {
				passedAll = false
			}
		}
		queenSnap := queenWatcher.Snapshot()
		if queenSnap.Status == "failed" {
			// Refresh live probe on audit so a freshly recovered Queen passes immediately
			queenSnap = queenWatcher.ProbeOnce(r.Context())
			if queenSnap.Status == "failed" {
				passedAll = false
			}
		}
		// Note: Do NOT auto-resume inside /audit; Queen explicitly resumes via POST /resume
		// only after verifying target health AND audit pass (prevents premature resume race).
		if !passedAll {
			w.WriteHeader(http.StatusConflict)
		}
		json.NewEncoder(w).Encode(map[string]interface{}{
			"status":          "audited",
			"passed":          passedAll,
			"audited_count":   len(results),
			"results":         results,
			"hive_paused":     engine.IsPaused(),
			"queen_integrity": queenSnap,
			"parity_audit":    parityAuditor.AuditParity(r.Context()),
		})
	})

	// Andor System Integrity: 1-to-1 Routa Specialist <-> Hermes Profile Parity Audit
	http.HandleFunc("/audit/parity", func(w http.ResponseWriter, r *http.Request) {
		report := parityAuditor.AuditParity(r.Context())
		w.Header().Set("Content-Type", "application/json")
		if !report.Passed {
			w.WriteHeader(http.StatusConflict)
		}
		_ = json.NewEncoder(w).Encode(report)
	})

	// Andor Expansion Validation Gate: validates newly scaffolded Routa specialist + Hermes profile
	// before activation (called by Coder Crew /dev/create & /dev/expand).
	http.HandleFunc("/expansion/validate", func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost {
			http.Error(w, "Method not allowed", http.StatusMethodNotAllowed)
			return
		}
		var req services.ExpansionValidationRequest
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			http.Error(w, "invalid expansion validation payload", http.StatusBadRequest)
			return
		}
		verdict := parityAuditor.ValidateExpansion(req)
		w.Header().Set("Content-Type", "application/json")
		if !verdict.Approved {
			w.WriteHeader(http.StatusUnprocessableEntity)
		}
		_ = json.NewEncoder(w).Encode(verdict)
	})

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
	http.Handle("/", restHandler)

	// mDNS Advertisement
	mDNSInstance := "Hive Integrity Monitor"
	mDNSService := "_a2a._tcp"
	mDNSDomain := "local."
	mDNSPort := 8187
	bindAddr := cfg.Server.Addr
	if portStr := strings.TrimPrefix(bindAddr, "localhost:"); portStr != bindAddr {
		fmt.Sscanf(portStr, "%d", &mDNSPort)
	} else if portStr := strings.TrimPrefix(bindAddr, ":"); portStr != bindAddr {
		fmt.Sscanf(portStr, "%d", &mDNSPort)
	}

	mdnsServer, err := zeroconf.Register(mDNSInstance, mDNSService, mDNSDomain, mDNSPort, []string{"version=2.0", "type=monitor"}, nil)
	if err != nil {
		log.Printf("Failed to start mDNS advertiser: %v", err)
	} else {
		defer mdnsServer.Shutdown()
		log.Printf("mDNS registered: %s on port %d", mDNSInstance, mDNSPort)
	}

	// TLS Config
	caCert, err := os.ReadFile(cfg.Server.CAFile)
	if err != nil {
		log.Fatalf("Failed to read CA cert: %v", err)
	}
	caCertPool := x509.NewCertPool()
	caCertPool.AppendCertsFromPEM(caCert)

	tlsConfig := &tls.Config{
		MinVersion: tls.VersionTLS12,
		ClientAuth: tls.RequireAndVerifyClientCert,
		ClientCAs:  caCertPool,
	}

	log.Printf("Hive Integrity Monitor listening on https://%s", bindAddr)
	server := &http.Server{
		Addr:      bindAddr,
		TLSConfig: tlsConfig,
	}

	if err := server.ListenAndServeTLS(cfg.Server.CertFile, cfg.Server.KeyFile); err != nil {
		log.Fatalf("Hive Integrity Monitor server failed: %v", err)
	}
}
