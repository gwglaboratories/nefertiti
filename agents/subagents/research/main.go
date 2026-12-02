package main

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"fmt"
	"iter"
	"log"
	"net/http"
	"os"
	"strings"
	"sync"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2asrv"
	"github.com/grandcat/zeroconf"
	"gopkg.in/yaml.v3"

	"agents/redundancy"
	"agents/subagents/research/api"
	"agents/subagents/research/services"
)

var (
	researchMu            sync.RWMutex
	researchStatus        = redundancy.StatusHealthy
	researchFailureReason string
)

// MustafaExecutor implements the a2asrv.AgentExecutor interface for research tasks.
type MustafaExecutor struct {
	Config *Config
	Core   *services.ResearchCore
}

func (e *MustafaExecutor) Execute(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	log.Printf("Mustafa: Delegating research task %s to ResearchCore", execCtx.TaskID)
	return e.Core.Execute(ctx, execCtx)
}

// Cancel handles task cancellation.
func (e *MustafaExecutor) Cancel(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	return func(yield func(a2a.Event, error) bool) {
		log.Printf("Mustafa (Research): Canceling Task ID: %s", execCtx.TaskID)
		msg := a2a.NewMessageForTask(a2a.MessageRoleAgent, execCtx, a2a.NewTextPart(fmt.Sprintf("Mustafa: Task %s cancellation confirmed.", execCtx.TaskID)))
		if !yield(msg, nil) {
			return
		}
	}
}

// MustafaCardProducer implements a2asrv.ExtendedAgentCardProducer.
type MustafaCardProducer struct{}

func (p *MustafaCardProducer) ExtendedCard(ctx context.Context, req *a2a.GetExtendedAgentCardRequest) (*a2a.AgentCard, error) {
	return &a2a.AgentCard{
		Name:        "Mustafa Research Agent",
		Description: "Specialized agent for academic and technical research.",
		Capabilities: a2a.AgentCapabilities{
			Streaming:         true,
			ExtendedAgentCard: true,
		},
		Skills: services.GetSkills(),
		SupportedInterfaces: []*a2a.AgentInterface{
			{
				URL:             "https://localhost:8182",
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
	cfg.Server.Addr = ":8182" // Default
	cfg.Server.CertFile = "certs/research.crt"
	cfg.Server.KeyFile = "certs/research.key"
	cfg.Server.CAFile = "certs/ca.crt"
	cfg.LLM.Cloud.URL = "https://api.ollama.com"

	data, err := os.ReadFile("config.yaml")
	if err == nil {
		yaml.Unmarshal(data, cfg)
	}

	// Overwrite server address with research specific mapping if present
	if cfg.Coordinator.Subagents.Research != "" {
		cfg.Server.Addr = cfg.Coordinator.Subagents.Research
	}
	
	// Ensure Coordinator URL is set for internal API calls
	if cfg.Agents.Coordinator == "" && cfg.Coordinator.Address != "" {
		cfg.Agents.Coordinator = "https://" + cfg.Coordinator.Address
	}

	return cfg
}

func main() {
	fmt.Println("Starting Mustafa Research Agent (A2A Protocol)...")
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

	// 1. Create the request handler
	coordAPI := api.NewCoordinatorClient(cfg.Agents.Coordinator, cfg.Server.CertFile, cfg.Server.KeyFile, cfg.Server.CAFile)
	ollamaClient := services.NewOllamaClient(apiKey, apiUrl)
	core := services.NewResearchCore(ollamaClient, coordAPI, model)

	executor := &MustafaExecutor{Config: cfg, Core: core}
	caps := a2a.AgentCapabilities{
		Streaming:         true,
		ExtendedAgentCard: true,
	}
	requestHandler := a2asrv.NewHandler(executor,
		a2asrv.WithCapabilityChecks(&caps),
		a2asrv.WithExtendedAgentCardProducer(&MustafaCardProducer{}),
	)

	// 2. Wrap the handler into a REST transport implementation
	restHandler := a2asrv.NewRESTHandler(requestHandler)

	// 3. Register handler with HTTP server
	http.Handle("/extendedAgentCard", restHandler)
	http.Handle("/message:stream", restHandler)

	cardProducer := &MustafaCardProducer{}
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

	// Redundancy & health endpoints for Queen Oversight / Dev Agent recovery
	http.HandleFunc("/health", func(w http.ResponseWriter, r *http.Request) {
		researchMu.RLock()
		st := researchStatus
		reason := researchFailureReason
		researchMu.RUnlock()

		w.Header().Set("Content-Type", "application/json")
		if st != redundancy.StatusHealthy {
			w.WriteHeader(http.StatusServiceUnavailable)
		}
		json.NewEncoder(w).Encode(map[string]interface{}{
			"agent":  "Mustafa Research Agent",
			"status": st,
			"reason": reason,
		})
	})

	http.HandleFunc("/simulate_failure", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			Reason string `json:"reason"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		if req.Reason == "" {
			req.Reason = "Simulated Research Agent failure"
		}
		researchMu.Lock()
		researchStatus = redundancy.StatusFailed
		researchFailureReason = req.Reason
		researchMu.Unlock()

		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]string{"status": "failed", "reason": req.Reason})
	})

	http.HandleFunc("/recover", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			HealedBy string `json:"healed_by"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		if req.HealedBy == "" {
			req.HealedBy = string(redundancy.RoleDevAgent)
		}
		researchMu.Lock()
		prev := researchFailureReason
		researchStatus = redundancy.StatusHealthy
		researchFailureReason = ""
		researchMu.Unlock()

		log.Printf("Mustafa: Recovered by %s (previous error: %s)", req.HealedBy, prev)
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]string{
			"status":         "healthy",
			"healed_by":      req.HealedBy,
			"previous_error": prev,
		})
	})

	http.Handle("/", restHandler) // Fallback

	// 4. mDNS Advertisement
	mDNSInstance := "Mustafa Research Agent"
	mDNSService := "_a2a._tcp"
	mDNSDomain := "local."
	mDNSPort := 8182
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

	// 5. Configure TLS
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

	log.Printf("Mustafa Research Agent listening on https://%s", cfg.Server.Addr)

	server := &http.Server{
		Addr:      cfg.Server.Addr,
		TLSConfig: tlsConfig,
	}

	if err := server.ListenAndServeTLS(cfg.Server.CertFile, cfg.Server.KeyFile); err != nil {
		log.Fatalf("Critical Error: Start Mustafa server failed: %v", err)
	}
}
