package api

import (
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"os"
	"strings"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2asrv"
	"github.com/grandcat/zeroconf"

	"agents/coordinator/models"
	"agents/coordinator/services"
	"agents/redundancy"
)

type Server struct {
	Config  *models.Config
	Service *services.NefertitiExecutor
}

func NewServer(cfg *models.Config, service *services.NefertitiExecutor) *Server {
	return &Server{
		Config:  cfg,
		Service: service,
	}
}

func (s *Server) Start() error {
	caps := a2a.AgentCapabilities{
		Streaming:         true,
		ExtendedAgentCard: true,
	}
	cardProducer := &services.NefertitiCardProducer{}

	// Register A2A Request Handler
	requestHandler := a2asrv.NewHandler(
		s.Service,
		a2asrv.WithCapabilityChecks(&caps),
		a2asrv.WithExtendedAgentCardProducer(cardProducer),
	)

	restHandler := a2asrv.NewRESTHandler(requestHandler)

	http.Handle("/extendedAgentCard", restHandler)
	http.Handle("/message:stream", restHandler)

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

	// Redundancy & core.png Oversight Control Endpoints
	http.HandleFunc("/redundancy/status", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		if s.Service == nil || s.Service.Redundancy == nil {
			json.NewEncoder(w).Encode(map[string]interface{}{
				"status":      "uninitialized",
				"hive_paused": false,
			})
			return
		}
		mgr := s.Service.Redundancy
		hStatus, hReason := mgr.HiveMonitor.GetStatus()
		sStatus, sReason := mgr.SecMonitor.GetStatus()
		json.NewEncoder(w).Encode(map[string]interface{}{
			"escalation_level":        mgr.GetCurrentLevel(),
			"hive_paused":             mgr.HiveMonitor.IsPaused(),
			"pause_state":             mgr.HiveMonitor.GetPauseState(),
			"hive_monitor_status":     hStatus,
			"hive_monitor_reason":     hReason,
			"security_monitor_status": sStatus,
			"security_monitor_reason": sReason,
			"queen_takeover_active":   mgr.Queen.IsTakeoverActive(),
			"queen_takeover_count":    mgr.Queen.GetTakeoverCount(),
			"remediations":            mgr.Queen.GetRemediations(),
			"queen_logs":              mgr.Queen.GetLogs(),
			"incidents_count":         len(mgr.GetIncidents()),
		})
	})

	http.HandleFunc("/redundancy/pause", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		if s.Service == nil || s.Service.Redundancy == nil {
			http.Error(w, "redundancy manager unavailable", http.StatusServiceUnavailable)
			return
		}
		var req struct {
			FailedAgent string `json:"failed_agent"`
			Reason      string `json:"reason"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		if req.Reason == "" {
			req.Reason = "Manual or external emergency hive pause"
		}
		if req.FailedAgent == "" {
			req.FailedAgent = "manual"
		}
		ps := s.Service.Redundancy.HiveMonitor.PauseHive(redundancy.RoleQueen, req.FailedAgent, req.Reason)
		s.Service.SyncHiveMonitorPause(true, req.FailedAgent, req.Reason)
		json.NewEncoder(w).Encode(ps)
	})

	http.HandleFunc("/redundancy/resume", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		if s.Service == nil || s.Service.Redundancy == nil {
			http.Error(w, "redundancy manager unavailable", http.StatusServiceUnavailable)
			return
		}
		var req struct {
			Reason string `json:"reason"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		if req.Reason == "" {
			req.Reason = "Hive resumed after verification"
		}
		ps := s.Service.Redundancy.HiveMonitor.ResumeHive(redundancy.RoleQueen, req.Reason)
		s.Service.SyncHiveMonitorPause(false, "", req.Reason)
		json.NewEncoder(w).Encode(ps)
	})

	// core.png: Receives error/malfunction notifications from Hive Integrity Monitor or Security Agent
	// -> Pause Hive Activity Immediately -> Identify Failed Agent -> Delegate Fix (Dev Agent vs Queen) -> Re-Audit -> Resume
	http.HandleFunc("/redundancy/incident", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		if s.Service == nil || s.Service.Redundancy == nil {
			http.Error(w, "redundancy manager unavailable", http.StatusServiceUnavailable)
			return
		}
		var req struct {
			Source      string `json:"source"`
			FailedAgent string `json:"failed_agent"`
			ProcessID   string `json:"process_id"`
			Reason      string `json:"reason"`
		}
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			http.Error(w, "invalid incident payload", http.StatusBadRequest)
			return
		}
		if req.FailedAgent == "" {
			req.FailedAgent = "unknown_agent"
		}
		if req.Reason == "" {
			req.Reason = "Reported agent malfunction"
		}
		triggeredBy := redundancy.AgentRole(req.Source)
		if triggeredBy == "" {
			triggeredBy = redundancy.RoleHiveMonitor
		}

		mgr := s.Service.Redundancy
		log.Printf("👑 Queen Incident Handler: Received alert from %s — failed_agent='%s' (task=%s): %s",
			triggeredBy, req.FailedAgent, req.ProcessID, req.Reason)

		// Serialized Pause -> Identify Failed Agent -> Fix -> Re-Audit -> Resume
		pauseState, rec, remErr := mgr.HandleExternalIncident(triggeredBy, req.FailedAgent, req.Reason)
		if !mgr.HiveMonitor.IsPaused() {
			s.Service.SyncHiveMonitorPause(false, "", "Incident resolved and re-audited.")
		}

		statusCode := http.StatusOK
		errStr := ""
		if remErr != nil {
			statusCode = http.StatusInternalServerError
			errStr = remErr.Error()
		}
		w.WriteHeader(statusCode)
		json.NewEncoder(w).Encode(map[string]interface{}{
			"pause_state": pauseState,
			"remediation": rec,
			"hive_paused": mgr.HiveMonitor.IsPaused(),
			"error":       errStr,
		})
	})

	// External security telemetry ingestion endpoint for Queen's independent security oversight
	// (core.png: "Queen Oversight: Missed Vulnerability OR Vulnerability in Security Agent?")
	http.HandleFunc("/redundancy/security/report_missed", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		if s.Service == nil || s.Service.Redundancy == nil {
			http.Error(w, "redundancy manager unavailable", http.StatusServiceUnavailable)
			return
		}
		var req struct {
			Description string `json:"description"`
			Source      string `json:"source"`
		}
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil || strings.TrimSpace(req.Description) == "" {
			http.Error(w, "description is required", http.StatusBadRequest)
			return
		}
		desc := strings.TrimSpace(req.Description)
		if req.Source != "" {
			desc = fmt.Sprintf("[%s] %s", strings.TrimSpace(req.Source), desc)
		}
		mgr := s.Service.Redundancy
		mgr.SecMonitor.ReportMissedVulnerability(desc)
		log.Printf("🚨 Queen Security Oversight: External missed vulnerability telemetry ingested: %s", desc)
		json.NewEncoder(w).Encode(map[string]interface{}{
			"status":                 "recorded",
			"missed_vulnerabilities": mgr.SecMonitor.GetMissedVulnerabilities(),
		})
	})

	// Custom /agents endpoint to inject static subagents
	http.HandleFunc("/agents", func(w http.ResponseWriter, r *http.Request) {
		log.Printf("Coordinator: Serving custom /agents registry...")
		agents := []a2a.AgentCard{}

		// 1. Add Coordinator itself
		coordCard, _ := cardProducer.ExtendedCard(r.Context(), nil)
		agents = append(agents, *coordCard)

		// 2. Inject Static Agents from Config
		if s.Config.Coordinator.Subagents.Security != "" {
			agents = append(agents, a2a.AgentCard{
				Name:        "Jacque Security Agent",
				Description: "Specialized agent for cybersecurity (Static Registry)",
				Capabilities: a2a.AgentCapabilities{Streaming: true},
				SupportedInterfaces: []*a2a.AgentInterface{
					{
						URL:             s.Config.Coordinator.Subagents.Security,
						ProtocolBinding: a2a.TransportProtocolHTTPJSON,
						ProtocolVersion: a2a.Version,
					},
				},
			})
		}

		if s.Config.Coordinator.Subagents.Research != "" {
			agents = append(agents, a2a.AgentCard{
				Name:        "Mustafa R&D Agent",
				Description: "Specialized agent for research and analysis (Static Registry)",
				Capabilities: a2a.AgentCapabilities{Streaming: true},
				SupportedInterfaces: []*a2a.AgentInterface{
					{
						URL:             s.Config.Coordinator.Subagents.Research,
						ProtocolBinding: a2a.TransportProtocolHTTPJSON,
						ProtocolVersion: a2a.Version,
					},
				},
			})
		}

		if s.Config.Coordinator.Subagents.CoderCrew != "" {
			agents = append(agents, a2a.AgentCard{
				Name:        "Coder Crew Agent",
				Description: "Development Agent for building, testing, and remediating agents/tools",
				Capabilities: a2a.AgentCapabilities{Streaming: true},
				SupportedInterfaces: []*a2a.AgentInterface{
					{
						URL:             s.Config.Coordinator.Subagents.CoderCrew,
						ProtocolBinding: a2a.TransportProtocolHTTPJSON,
						ProtocolVersion: a2a.Version,
					},
				},
			})
		}

		if s.Config.Coordinator.Subagents.HiveMonitor != "" {
			agents = append(agents, a2a.AgentCard{
				Name:        "Hive Integrity Monitor",
				Description: "Continuous real-time audit and process integrity supervisor",
				Capabilities: a2a.AgentCapabilities{Streaming: true},
				SupportedInterfaces: []*a2a.AgentInterface{
					{
						URL:             s.Config.Coordinator.Subagents.HiveMonitor,
						ProtocolBinding: a2a.TransportProtocolHTTPJSON,
						ProtocolVersion: a2a.Version,
					},
				},
			})
		}

		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(agents)
	})

	http.Handle("/", restHandler)

	// mDNS Advertisement
	mDNSInstance := "Nefertiti Coordinator"
	mDNSService := "_a2a._tcp"
	mDNSDomain := "local."
	mDNSPort := 8181

	bindAddr := s.Config.Server.Addr
	if s.Config.Coordinator.Address != "" {
		bindAddr = s.Config.Coordinator.Address
	}
	if portStr := strings.TrimPrefix(bindAddr, "localhost:"); portStr != bindAddr {
		fmt.Sscanf(portStr, "%d", &mDNSPort)
	} else if portStr := strings.TrimPrefix(bindAddr, ":"); portStr != bindAddr {
		fmt.Sscanf(portStr, "%d", &mDNSPort)
	}

	mdnsServer, err := zeroconf.Register(mDNSInstance, mDNSService, mDNSDomain, mDNSPort, []string{"version=2.0", "type=orchestrator"}, nil)
	if err != nil {
		log.Printf("Failed to start mDNS advertiser: %v", err)
	} else {
		defer mdnsServer.Shutdown()
		log.Printf("mDNS service registered: %s (%s) on port %d", mDNSInstance, mDNSService, mDNSPort)
	}

	// TLS Config
	caCert, err := os.ReadFile(s.Config.Server.CAFile)
	if err != nil {
		return fmt.Errorf("failed to read CA cert: %v", err)
	}
	caCertPool := x509.NewCertPool()
	caCertPool.AppendCertsFromPEM(caCert)

	tlsConfig := &tls.Config{
		ClientAuth: tls.RequireAndVerifyClientCert,
		ClientCAs:  caCertPool,
	}

	listenAddr := s.Config.Server.Addr
	if s.Config.Coordinator.Address != "" {
		listenAddr = s.Config.Coordinator.Address
	}
	log.Printf("Nefertiti Coordinator listening on https://%s", listenAddr)

	server := &http.Server{
		Addr:      listenAddr,
		TLSConfig: tlsConfig,
	}

	if err := server.ListenAndServeTLS(s.Config.Server.CertFile, s.Config.Server.KeyFile); err != nil {
		return fmt.Errorf("critical error: Start Nefertiti server failed: %v", err)
	}

	return nil
}
