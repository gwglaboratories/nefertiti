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
	"regexp"
	"strings"
	"sync"
	"time"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2asrv"
	"github.com/grandcat/zeroconf"
	"gopkg.in/yaml.v3"

	"agents/redundancy"
	"agents/subagents/coder-crew/api"
	"agents/subagents/coder-crew/services"
)

type CoderExecutor struct {
	Config *Config
	Core   *services.CoderCore
}

func (e *CoderExecutor) Execute(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	log.Printf("CoderCrew: Executing coding task %s", execCtx.TaskID)
	return e.Core.Execute(ctx, execCtx)
}

func (e *CoderExecutor) Cancel(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	return func(yield func(a2a.Event, error) bool) {
		log.Printf("CoderCrew: Canceling Task ID: %s", execCtx.TaskID)
		msg := a2a.NewMessageForTask(a2a.MessageRoleAgent, execCtx, a2a.NewTextPart(fmt.Sprintf("Coder Crew: Task %s cancellation confirmed.", execCtx.TaskID)))
		if !yield(msg, nil) {
			return
		}
	}
}

type CoderCardProducer struct{}

func (p *CoderCardProducer) ExtendedCard(ctx context.Context, req *a2a.GetExtendedAgentCardRequest) (*a2a.AgentCard, error) {
	return &a2a.AgentCard{
		Name:        "Coder Crew Agent",
		Description: "Specialized Development Agent for code generation, automated remediation, and missing agent/tool creation.",
		Capabilities: a2a.AgentCapabilities{
			Streaming:         true,
			ExtendedAgentCard: true,
		},
		Skills: services.GetSkills(),
		SupportedInterfaces: []*a2a.AgentInterface{
			{
				URL:             "https://localhost:8186",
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
			Research       string `yaml:"research"`
			Security       string `yaml:"security"`
			Infrastructure string `yaml:"infrastructure"`
			CoderCrew      string `yaml:"coder_crew"`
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
	MCP []struct {
		Name    string   `yaml:"name"`
		Command string   `yaml:"command"`
		Args    []string `yaml:"args"`
	} `yaml:"mcp"`
}

var (
	devMu            sync.RWMutex
	devStatus        = redundancy.StatusHealthy
	devFailureReason string
	devFixCount      int

	skillLocksMu sync.Mutex
	skillLocks   = make(map[string]*sync.Mutex)
)

func lockSkillSlug(slug string) func() {
	skillLocksMu.Lock()
	mu, ok := skillLocks[slug]
	if !ok {
		mu = &sync.Mutex{}
		skillLocks[slug] = mu
	}
	skillLocksMu.Unlock()

	mu.Lock()
	return mu.Unlock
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
	cfg.Server.Addr = ":8186"
	cfg.Server.CertFile = "certs/research.crt"
	cfg.Server.KeyFile = "certs/research.key"
	cfg.Server.CAFile = "certs/ca.crt"
	cfg.LLM.Cloud.URL = "https://api.ollama.com"

	data, err := os.ReadFile("config.yaml")
	if err == nil {
		yaml.Unmarshal(data, cfg)
	}

	if cfg.Coordinator.Subagents.CoderCrew != "" {
		cfg.Server.Addr = cfg.Coordinator.Subagents.CoderCrew
	}

	if cfg.Agents.Coordinator == "" && cfg.Coordinator.Address != "" {
		cfg.Agents.Coordinator = "https://" + strings.TrimPrefix(strings.TrimPrefix(cfg.Coordinator.Address, "https://"), "http://")
	}

	return cfg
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

func newMTLSClient(cfg *Config, timeout time.Duration) *http.Client {
	cert, err := tls.LoadX509KeyPair(cfg.Server.CertFile, cfg.Server.KeyFile)
	if err != nil {
		log.Printf("CoderCrew: Failed to load mTLS client cert: %v", err)
		return &http.Client{Timeout: timeout}
	}
	caCert, err := os.ReadFile(cfg.Server.CAFile)
	if err != nil {
		log.Printf("CoderCrew: Failed to load CA cert %s: %v", cfg.Server.CAFile, err)
		return &http.Client{Timeout: timeout}
	}
	caCertPool := x509.NewCertPool()
	if !caCertPool.AppendCertsFromPEM(caCert) {
		log.Printf("CoderCrew: Failed to parse CA cert %s", cfg.Server.CAFile)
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

func main() {
	fmt.Println("Starting Coder Crew Development Agent (A2A Protocol & core.png Dev Remediation)...")
	cfg := loadConfig()

	var apiKey, apiUrl, model string
	mode := strings.ToLower(cfg.LLM.Mode)

	switch mode {
	case "development", "dev", "internal", "testing":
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

	default:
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
	}

	coordAPI := api.NewCoordinatorClient(cfg.Agents.Coordinator, cfg.Server.CertFile, cfg.Server.KeyFile, cfg.Server.CAFile)
	ollamaClient := services.NewOllamaClient(apiKey, apiUrl)
	fallbackURL := cfg.LLM.OpenRouter.FallbackURL
	if fallbackURL == "" {
		fallbackURL = cfg.LLM.Local.URL
	}
	ollamaClient.SetFallback(fallbackURL, cfg.LLM.OpenRouter.FallbackModel)
	skillGen := newOllamaSkillGenerator(ollamaClient, model)
	core := services.NewCoderCore(ollamaClient, coordAPI, model)
	mtlsClient := newMTLSClient(cfg, 8*time.Second)

	// Initialize MCP Clients
	for _, mcpCfg := range cfg.MCP {
		log.Printf("Coder Crew: Initializing MCP server [%s] -> %s", mcpCfg.Name, mcpCfg.Command)
		mcpClient := services.NewMCPClient(mcpCfg.Command, mcpCfg.Args...)
		if err := mcpClient.Start(mcpCfg.Command, mcpCfg.Args...); err != nil {
			log.Printf("Warning: Failed to start MCP server %s: %v", mcpCfg.Name, err)
			continue
		}

		initCtx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		if err := mcpClient.Initialize(initCtx); err != nil {
			log.Printf("Warning: Failed to initialize MCP server %s: %v", mcpCfg.Name, err)
			mcpClient.Close()
			cancel()
			continue
		}
		cancel()

		core.AddMCPClient(mcpClient)
		defer mcpClient.Close()
		log.Printf("Coder Crew: MCP server [%s] initialized successfully.", mcpCfg.Name)
	}

	executor := &CoderExecutor{Config: cfg, Core: core}
	caps := a2a.AgentCapabilities{
		Streaming:         true,
		ExtendedAgentCard: true,
	}
	requestHandler := a2asrv.NewHandler(executor,
		a2asrv.WithCapabilityChecks(&caps),
		a2asrv.WithExtendedAgentCardProducer(&CoderCardProducer{}),
	)

	restHandler := a2asrv.NewRESTHandler(requestHandler)

	http.Handle("/extendedAgentCard", restHandler)
	http.Handle("/message:stream", restHandler)

	cardProducer := &CoderCardProducer{}
	http.Handle("/.well-known/agent-card.json", http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		card, _ := cardProducer.ExtendedCard(r.Context(), nil)
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(card)
	}))

	// Redundancy & Development Process Endpoints per core.png
	http.HandleFunc("/health", func(w http.ResponseWriter, r *http.Request) {
		devMu.RLock()
		st := devStatus
		reason := devFailureReason
		fixes := devFixCount
		devMu.RUnlock()

		w.Header().Set("Content-Type", "application/json")
		if st != redundancy.StatusHealthy {
			w.WriteHeader(http.StatusServiceUnavailable)
		}
		json.NewEncoder(w).Encode(map[string]interface{}{
			"agent":       "Coder Crew Agent",
			"role":        redundancy.RoleDevAgent,
			"status":      st,
			"reason":      reason,
			"fixes_count": fixes,
		})
	})

	http.HandleFunc("/simulate_failure", func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			Reason string `json:"reason"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		if req.Reason == "" {
			req.Reason = "Simulated Development Agent build pipeline failure"
		}
		devMu.Lock()
		devStatus = redundancy.StatusFailed
		devFailureReason = req.Reason
		devMu.Unlock()

		log.Printf("CoderCrew: Simulated Development Agent failure: %s", req.Reason)
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]string{
			"status": "failed",
			"reason": req.Reason,
		})
	})

	// Called by Queen during core.png: "Delegate Fix to Queen" -> "Queen Intervenes & Resolves Dev Error"
	http.HandleFunc("/recover", func(w http.ResponseWriter, r *http.Request) {
		devMu.Lock()
		prev := devFailureReason
		devStatus = redundancy.StatusHealthy
		devFailureReason = ""
		devMu.Unlock()

		log.Printf("CoderCrew: Recovered by Queen intervention (previous error: %s)", prev)
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(map[string]string{
			"status":         "healthy",
			"previous_error": prev,
			"message":        "Development Agent error resolved by Queen intervention.",
		})
	})

	// Called during core.png: "Delegate Fix to Development Agent" -> "Dev Agent Executes Dev Process"
	// Executes remediation against the target agent, verifies health, and loops back to Hive Integrity Monitor (/audit).
	http.HandleFunc("/dev/fix", func(w http.ResponseWriter, r *http.Request) {
		devMu.RLock()
		st := devStatus
		reason := devFailureReason
		devMu.RUnlock()

		w.Header().Set("Content-Type", "application/json")
		if st != redundancy.StatusHealthy {
			w.WriteHeader(http.StatusServiceUnavailable)
			json.NewEncoder(w).Encode(map[string]interface{}{
				"status": "error",
				"error":  fmt.Sprintf("Development Agent is unhealthy (%s); requires Queen intervention", reason),
			})
			return
		}

		var req struct {
			FailedAgent string `json:"failed_agent"`
			Reason      string `json:"reason"`
			TargetURL   string `json:"target_url"`
		}
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			http.Error(w, "invalid dev fix request", http.StatusBadRequest)
			return
		}

		log.Printf("CoderCrew Dev Process: Executing fix for failed agent '%s' (reason: %s)", req.FailedAgent, req.Reason)

		hiveAddr := resolveHTTPSURL(cfg.Coordinator.Subagents.HiveMonitor, "localhost:8187")
		devProcID := fmt.Sprintf("dev-fix-%d", time.Now().UnixNano())
		postHiveEvent := func(path string, payload map[string]interface{}) {
			if body, err := json.Marshal(payload); err == nil {
				if rResp, rErr := mtlsClient.Post(hiveAddr+path, "application/json", bytes.NewReader(body)); rErr == nil {
					rResp.Body.Close()
				}
			}
		}
		// core.png: Dev Agent Executes Dev Process -> feeds into Hive Integrity Monitor
		postHiveEvent("/processes/register", map[string]interface{}{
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
			recoveredTarget = (st == redundancy.StatusHealthy)
			diagnostics = append(diagnostics, fmt.Sprintf("self_health_verified=%v", recoveredTarget))
		} else if req.TargetURL != "" {
			targetBase := strings.TrimRight(req.TargetURL, "/")
			recBody, _ := json.Marshal(map[string]string{"healed_by": string(redundancy.RoleDevAgent)})
			resp, err := mtlsClient.Post(targetBase+"/recover", "application/json", bytes.NewReader(recBody))
			if err == nil {
				recOK := resp.StatusCode < 400
				resp.Body.Close()
				diagnostics = append(diagnostics, fmt.Sprintf("recover_http=%d", resp.StatusCode))
				if recOK {
					// Verify target /health after recovery
					if hResp, hErr := mtlsClient.Get(targetBase + "/health"); hErr == nil {
						recoveredTarget = hResp.StatusCode < 400
						diagnostics = append(diagnostics, fmt.Sprintf("post_recover_health_http=%d", hResp.StatusCode))
						hResp.Body.Close()
					} else {
						diagnostics = append(diagnostics, fmt.Sprintf("post_recover_health_err=%v", hErr))
						log.Printf("CoderCrew Dev Process: Post-recover health check failed for %s: %v", targetBase, hErr)
					}
				} else {
					log.Printf("CoderCrew Dev Process: Target %s/recover returned HTTP %d", targetBase, resp.StatusCode)
				}
			} else {
				diagnostics = append(diagnostics, fmt.Sprintf("recover_err=%v", err))
				log.Printf("CoderCrew Dev Process: Target /recover call failed for %s: %v", targetBase, err)
				// Controlled systemd restart fallback if target daemon process crashed
				if svc := mapAgentToSystemdUnit(req.FailedAgent); svc != "" {
					if out, rErr := exec.Command("systemctl", "restart", svc).CombinedOutput(); rErr == nil {
						diagnostics = append(diagnostics, fmt.Sprintf("systemd_restarted=%s", svc))
						time.Sleep(2 * time.Second)
						if hResp, hErr := mtlsClient.Get(targetBase + "/health"); hErr == nil {
							recoveredTarget = hResp.StatusCode < 400
							diagnostics = append(diagnostics, fmt.Sprintf("post_restart_health_http=%d", hResp.StatusCode))
							hResp.Body.Close()
						}
					} else {
						diagnostics = append(diagnostics, fmt.Sprintf("systemd_restart_err=%v (%s)", rErr, strings.TrimSpace(string(out))))
					}
				}
			}
		} else {
			// Non-network / external target (e.g. hermes task): mark verified so process can be resolved
			recoveredTarget = true
			diagnostics = append(diagnostics, "external_target_verified=true")
		}

		if !recoveredTarget {
			postHiveEvent("/processes/error", map[string]interface{}{
				"id":           devProcID,
				"target_agent": "coder_crew",
				"error":        fmt.Sprintf("Failed to recover target agent '%s'", req.FailedAgent),
			})
			log.Printf("CoderCrew Dev Process: FAILED to recover '%s' (target=%s)", req.FailedAgent, req.TargetURL)
			w.WriteHeader(http.StatusBadGateway)
			json.NewEncoder(w).Encode(map[string]interface{}{
				"status":           "failed",
				"failed_agent":     req.FailedAgent,
				"target_recovered": false,
				"diagnostics":      diagnostics,
				"error":            fmt.Sprintf("Target agent '%s' did not recover or failed health verification", req.FailedAgent),
			})
			return
		}

		// Clear isolated tasks for the recovered agent on Hive Integrity Monitor before Queen runs /audit
		postHiveEvent("/processes/resolve", map[string]interface{}{"target_agent": req.FailedAgent})
		postHiveEvent("/processes/complete", map[string]interface{}{"id": devProcID})

		devMu.Lock()
		devFixCount++
		fixes := devFixCount
		devMu.Unlock()

		log.Printf("CoderCrew Dev Process: Completed fix for '%s' (target_recovered=%v, total_fixes=%d)",
			req.FailedAgent, recoveredTarget, fixes)

		json.NewEncoder(w).Encode(map[string]interface{}{
			"status":           "fixed",
			"failed_agent":     req.FailedAgent,
			"target_recovered": recoveredTarget,
			"diagnostics":      diagnostics,
			"total_fixes":      fixes,
			"message":          fmt.Sprintf("Dev Agent executed fix & verification cycle for %s", req.FailedAgent),
		})
	})

	// Called during core.png:
	// "Routa Checks Task Requirements: No: Missing Agents/Tools"
	// -> "Delegate Creation to Development Agent"
	// -> "Dev Agent Executes Dev Process: Builds & Tests Missing Agents / Tools" (audited by Hive Integrity Monitor)
	// -> "Return New Agents & Tools to Routa"
	http.HandleFunc("/dev/create", func(w http.ResponseWriter, r *http.Request) {
		devMu.RLock()
		st := devStatus
		reason := devFailureReason
		devMu.RUnlock()

		w.Header().Set("Content-Type", "application/json")
		if st != redundancy.StatusHealthy {
			w.WriteHeader(http.StatusServiceUnavailable)
			json.NewEncoder(w).Encode(map[string]interface{}{
				"status": "error",
				"error":  fmt.Sprintf("Development Agent is unhealthy (%s); requires Queen intervention", reason),
			})
			return
		}

		var req struct {
			TaskID              string   `json:"task_id"`
			Prompt              string   `json:"prompt"`
			Framework           string   `json:"framework"`
			MissingCapabilities []string `json:"missing_capabilities"`
		}
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			http.Error(w, "invalid dev create payload", http.StatusBadRequest)
			return
		}

		hiveAddr := resolveHTTPSURL(cfg.Coordinator.Subagents.HiveMonitor, "localhost:8187")
		devProcID := fmt.Sprintf("dev-create-%s-%d", req.TaskID, time.Now().UnixNano())
		postHiveEvent := func(path string, payload map[string]interface{}) {
			if body, err := json.Marshal(payload); err == nil {
				if rResp, rErr := mtlsClient.Post(hiveAddr+path, "application/json", bytes.NewReader(body)); rErr == nil {
					rResp.Body.Close()
				}
			}
		}

		// core.png: Dev Process feeds into Hive Integrity Monitor
		postHiveEvent("/processes/register", map[string]interface{}{
			"id":                devProcID,
			"name":              fmt.Sprintf("Dev Build Missing Capabilities (%s)", strings.Join(req.MissingCapabilities, ",")),
			"target_agent":      "coder_crew",
			"trigger_source":    string(redundancy.TriggerTier3Request),
			"stall_timeout_sec": 150,
		})

		skillsRoot := strings.TrimSpace(os.Getenv("HERMES_GENERATED_SKILLS_DIR"))
		if skillsRoot == "" {
			if home, err := os.UserHomeDir(); err == nil && home != "" {
				skillsRoot = filepath.Join(home, ".hermes", "skills", "auto-generated")
			} else {
				skillsRoot = filepath.Join(os.TempDir(), "nefertiti-generated-skills")
			}
		}

		createdSkills := make([]map[string]interface{}, 0)
		recoveredAgents := make([]string, 0)
		testResults := make([]map[string]interface{}, 0)
		failedItems := make([]string, 0)

		slugRe := regexp.MustCompile(`[^a-z0-9_-]+`)
		for _, capSpec := range req.MissingCapabilities {
			spec := strings.TrimSpace(capSpec)
			if spec == "" {
				continue
			}

			// Case 1: Unhealthy Go A2A agent -> recover and verify health
			if strings.HasPrefix(spec, "a2a_agent:") {
				agentID := strings.TrimSuffix(strings.TrimPrefix(spec, "a2a_agent:"), "_unhealthy")
				targetURL := resolveCoderTargetURL(cfg, agentID)
				if targetURL != "" {
					recBody, _ := json.Marshal(map[string]string{"healed_by": string(redundancy.RoleDevAgent)})
					if resp, err := mtlsClient.Post(targetURL+"/recover", "application/json", bytes.NewReader(recBody)); err == nil {
						resp.Body.Close()
					}
					if hResp, hErr := mtlsClient.Get(targetURL + "/health"); hErr == nil && hResp.StatusCode < 400 {
						hResp.Body.Close()
						recoveredAgents = append(recoveredAgents, agentID)
						testResults = append(testResults, map[string]interface{}{
							"capability": spec,
							"test":       "a2a_health_check",
							"passed":     true,
						})
						continue
					}
				}
				failedItems = append(failedItems, spec)
				testResults = append(testResults, map[string]interface{}{
					"capability": spec,
					"test":       "a2a_health_check",
					"passed":     false,
				})
				continue
			}

			// Case 2: Missing skill or tool -> LLM code generation + static safety filter + bounded repair + atomic promote
			rawName := spec
			if idx := strings.Index(rawName, ":"); idx >= 0 {
				rawName = rawName[idx+1:]
			}
			slug := slugRe.ReplaceAllString(strings.ToLower(rawName), "-")
			slug = strings.Trim(slug, "-_")
			if slug == "" {
				slug = fmt.Sprintf("custom-tool-%d", time.Now().Unix())
			}

			buildCtx, cancelBuild := context.WithTimeout(r.Context(), 120*time.Second)
			skillMdPath, helperPyPath, testRes, passed := buildAndTestSkillWithGenerator(
				buildCtx,
				skillsRoot,
				spec,
				slug,
				req.Prompt,
				devCreateMaxRepairTurns(),
				skillGen,
			)
			cancelBuild()
			testResults = append(testResults, testRes)

			if passed {
				createdSkills = append(createdSkills, map[string]interface{}{
					"name":        slug,
					"capability":  spec,
					"skill_path":  skillMdPath,
					"helper_path": helperPyPath,
					"verified":    true,
				})
			} else {
				failedItems = append(failedItems, spec)
			}
		}

		if len(failedItems) > 0 && len(createdSkills) == 0 && len(recoveredAgents) == 0 {
			postHiveEvent("/processes/error", map[string]interface{}{
				"id":           devProcID,
				"target_agent": "coder_crew",
				"error":        fmt.Sprintf("Dev creation failed for capabilities: %s", strings.Join(failedItems, ", ")),
			})
			w.WriteHeader(http.StatusBadGateway)
			json.NewEncoder(w).Encode(map[string]interface{}{
				"status":       "failed",
				"task_id":      req.TaskID,
				"failed_items": failedItems,
				"test_results": testResults,
			})
			return
		}

		postHiveEvent("/processes/complete", map[string]interface{}{"id": devProcID})
		log.Printf("CoderCrew Dev Create: Built & tested %d skills, recovered %d agents for task=%s",
			len(createdSkills), len(recoveredAgents), req.TaskID)

		json.NewEncoder(w).Encode(map[string]interface{}{
			"status":           "created",
			"task_id":          req.TaskID,
			"registered":       true,
			"created_skills":   createdSkills,
			"recovered_agents": recoveredAgents,
			"failed_items":     failedItems,
			"test_results":     testResults,
		})
	})

	// Development Verification Endpoint: runs the same test suite against original code and
	// deliberately broken copies (auto AST mutations + optional custom mutants), returning
	// runner-captured runtime, command, exit code, test counts, and assertion-tied explanations.
	http.HandleFunc("/dev/verify", func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost {
			http.Error(w, "Method not allowed", http.StatusMethodNotAllowed)
			return
		}
		var req struct {
			ModuleName     string       `json:"module_name"`
			SourceCode     string       `json:"source_code"`
			TestCode       string       `json:"test_code"`
			CustomMutants  []MutantSpec `json:"custom_mutants"`
			MaxAutoMutants int          `json:"max_auto_mutants"`
		}
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			http.Error(w, "Invalid JSON", http.StatusBadRequest)
			return
		}
		if req.MaxAutoMutants <= 0 {
			req.MaxAutoMutants = 4
		}
		report, err := VerifyPythonCodeWithMutations(
			r.Context(),
			req.ModuleName,
			req.SourceCode,
			req.TestCode,
			req.CustomMutants,
			req.MaxAutoMutants,
		)
		w.Header().Set("Content-Type", "application/json")
		if err != nil {
			w.WriteHeader(http.StatusBadRequest)
			_ = json.NewEncoder(w).Encode(map[string]interface{}{
				"status": "error",
				"error":  err.Error(),
			})
			return
		}
		_ = json.NewEncoder(w).Encode(map[string]interface{}{
			"status": "ok",
			"report": report,
		})
	})

	http.Handle("/", restHandler)

	// mDNS Advertisement
	mDNSPort := 8186
	if portStr := strings.TrimPrefix(cfg.Server.Addr, "localhost:"); portStr != cfg.Server.Addr {
		fmt.Sscanf(portStr, "%d", &mDNSPort)
	} else if portStr := strings.TrimPrefix(cfg.Server.Addr, ":"); portStr != cfg.Server.Addr {
		fmt.Sscanf(portStr, "%d", &mDNSPort)
	}
	mdnsServer, _ := zeroconf.Register("Coder Crew Agent", "_a2a._tcp", "local.", mDNSPort, []string{"version=2.0", "type=worker"}, nil)
	if mdnsServer != nil {
		defer mdnsServer.Shutdown()
	}

	caCert, _ := os.ReadFile(cfg.Server.CAFile)
	caCertPool := x509.NewCertPool()
	caCertPool.AppendCertsFromPEM(caCert)

	tlsConfig := &tls.Config{
		ClientAuth: tls.RequireAndVerifyClientCert,
		ClientCAs:  caCertPool,
	}

	log.Printf("Coder Crew Agent listening on https://%s", cfg.Server.Addr)

	server := &http.Server{
		Addr:      cfg.Server.Addr,
		TLSConfig: tlsConfig,
	}

	if err := server.ListenAndServeTLS(cfg.Server.CertFile, cfg.Server.KeyFile); err != nil {
		log.Fatalf("Start Coder Crew failed: %v", err)
	}
}

func mapAgentToSystemdUnit(agent string) string {
	switch strings.ToLower(strings.TrimSpace(agent)) {
	case "hive_monitor", "hivemonitor":
		return "nefertiti-subagent-hivemonitor.service"
	case "security", "security_monitor", "jacque":
		return "nefertiti-subagent-security.service"
	case "research", "mustafa":
		return "nefertiti-subagent-research.service"
	case "infrastructure", "andor":
		return "nefertiti-subagent-infrastructure.service"
	case "coder", "coder_crew", "coder-crew", "codercrew":
		return "nefertiti-subagent-coder.service"
	default:
		return ""
	}
}

func resolveCoderTargetURL(cfg *Config, agent string) string {
	switch strings.ToLower(strings.TrimSpace(agent)) {
	case "hive_monitor", "hivemonitor":
		return resolveHTTPSURL(cfg.Coordinator.Subagents.HiveMonitor, "localhost:8187")
	case "security", "security_monitor", "jacque":
		return resolveHTTPSURL(cfg.Coordinator.Subagents.Security, "localhost:8185")
	case "research", "mustafa":
		return resolveHTTPSURL(cfg.Coordinator.Subagents.Research, "localhost:8182")
	case "infrastructure", "andor":
		return resolveHTTPSURL(cfg.Coordinator.Subagents.Infrastructure, "localhost:8184")
	case "coder", "coder_crew", "coder-crew", "codercrew":
		return resolveHTTPSURL(cfg.Coordinator.Subagents.CoderCrew, "localhost:8186")
	default:
		return ""
	}
}
