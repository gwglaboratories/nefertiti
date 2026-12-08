package services

import (
	"bytes"
	"context"
	"crypto/rsa"
	"crypto/tls"
	"crypto/x509"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"iter"
	"log"
	"math/big"
	"net"
	"net/http"
	"net/url"
	"os"
	"strings"
	"sync/atomic"
	"time"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2aclient"
	"github.com/a2aproject/a2a-go/v2/a2asrv"
	"github.com/golang-jwt/jwt/v5"
	"github.com/grandcat/zeroconf"

	"agents/coordinator/models"
	"agents/coordinator/repository"
	"agents/redundancy"
)

// NefertitiExecutor implements the a2asrv.AgentExecutor interface.
type NefertitiExecutor struct {
	Config          *models.Config
	Repo            repository.ConversationRepository
	Ollama          *OllamaClient
	Redundancy      *redundancy.RedundancyManager
	authURLCache    string
	mustafaURLCache string
	verifyJWTFn     func(ctx context.Context, tokenString string) (*jwt.Token, error)
	delegateFn      func(ctx context.Context, execCtx *a2asrv.ExecutorContext, agentName string, yield func(a2a.Event, error) bool) (string, error)
}

// SetRedundancyManager wires the shared RedundancyManager for Pause Gate and Oversight.
func (e *NefertitiExecutor) SetRedundancyManager(mgr *redundancy.RedundancyManager) {
	e.Redundancy = mgr
}

// IsHivePaused reports whether core.png's "Pause Hive Activity Immediately" gate is active.
func (e *NefertitiExecutor) IsHivePaused() bool {
	if e.Redundancy == nil || e.Redundancy.HiveMonitor == nil {
		return false
	}
	return e.Redundancy.HiveMonitor.IsPaused()
}

// GetPauseState returns the detailed pause state.
func (e *NefertitiExecutor) GetPauseState() redundancy.HivePauseState {
	if e.Redundancy == nil || e.Redundancy.HiveMonitor == nil {
		return redundancy.HivePauseState{}
	}
	return e.Redundancy.HiveMonitor.GetPauseState()
}

func (e *NefertitiExecutor) hiveMonitorURL() string {
	addr := strings.TrimSpace(e.Config.Coordinator.Subagents.HiveMonitor)
	if addr == "" {
		addr = "localhost:8187"
	}
	if strings.HasPrefix(addr, ":") {
		addr = "localhost" + addr
	}
	if !strings.HasPrefix(addr, "http://") && !strings.HasPrefix(addr, "https://") {
		addr = "https://" + addr
	}
	return strings.TrimRight(addr, "/")
}

func (e *NefertitiExecutor) postHiveMonitorEvent(httpClient *http.Client, path string, payload map[string]interface{}) {
	data, err := json.Marshal(payload)
	if err != nil {
		return
	}
	c := &http.Client{
		Transport: httpClient.Transport,
		Timeout:   4 * time.Second,
	}
	resp, err := c.Post(e.hiveMonitorURL()+path, "application/json", bytes.NewReader(data))
	if err != nil {
		log.Printf("Nefertiti: HiveMonitor event %s failed: %v", path, err)
		return
	}
	resp.Body.Close()
}

// SyncHiveMonitorPause mirrors Coordinator's pause/resume state to the remote Hive Integrity Monitor (:8187).
func (e *NefertitiExecutor) SyncHiveMonitorPause(paused bool, failedAgent, reason string) {
	if e.Config == nil {
		return
	}
	cert, err := tls.LoadX509KeyPair(e.Config.Server.CertFile, e.Config.Server.KeyFile)
	if err != nil {
		return
	}
	caCert, err := os.ReadFile(e.Config.Server.CAFile)
	if err != nil {
		log.Printf("Nefertiti: SyncHiveMonitorPause failed to read CA cert: %v", err)
		return
	}
	caCertPool := x509.NewCertPool()
	if !caCertPool.AppendCertsFromPEM(caCert) {
		log.Printf("Nefertiti: SyncHiveMonitorPause failed to parse CA cert")
		return
	}
	httpClient := &http.Client{
		Transport: &http.Transport{
			TLSClientConfig: &tls.Config{
				MinVersion:   tls.VersionTLS12,
				Certificates: []tls.Certificate{cert},
				RootCAs:      caCertPool,
			},
		},
		Timeout: 4 * time.Second,
	}
	if paused {
		e.postHiveMonitorEvent(httpClient, "/pause", map[string]interface{}{
			"triggered_by": string(redundancy.RoleQueen),
			"failed_agent": failedAgent,
			"reason":       reason,
		})
	} else {
		e.postHiveMonitorEvent(httpClient, "/resume", map[string]interface{}{
			"resumed_by": string(redundancy.RoleQueen),
			"reason":     reason,
		})
	}
}

func NewCoreService(cfg *models.Config, repo repository.ConversationRepository) *NefertitiExecutor {
	var apiKey, apiUrl, model string
	mode := strings.ToLower(cfg.LLM.Mode)

	var fallbackUrl, fallbackModel string
	var isOpenRouter bool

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

	default: // "production", "prod", or default
		isOpenRouter = true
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
		fallbackUrl = cfg.LLM.OpenRouter.FallbackURL
		if fallbackUrl == "" {
			fallbackUrl = cfg.LLM.Local.URL
		}
		if fallbackUrl == "" {
			fallbackUrl = "http://localhost:11434"
		}
		fallbackModel = cfg.LLM.OpenRouter.FallbackModel
		if fallbackModel == "" {
			fallbackModel = cfg.LLM.Model
		}
		if fallbackModel == "" {
			fallbackModel = "gemma4:e2b"
		}
	}

	ollama := NewOllamaClient(apiKey, apiUrl, model)
	if isOpenRouter {
		ollama.IsOpenRouter = true
		ollama.FallbackURL = fallbackUrl
		ollama.FallbackModel = fallbackModel
	}
	return &NefertitiExecutor{
		Config: cfg,
		Repo:   repo,
		Ollama: ollama,
	}
}

func (e *NefertitiExecutor) Execute(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	return func(yield func(a2a.Event, error) bool) {
		defer func() {
			if r := recover(); r != nil {
				log.Printf("Nefertiti: PANIC RECOVERED in Execute: %v", r)
				_ = yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart(fmt.Sprintf("Coordinator Panic: %v", r))), nil)
				_ = yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateFailed, nil), nil)
			}
		}()

		log.Printf("Nefertiti: Executing task %s with message parts: %d", execCtx.TaskID, len(execCtx.Message.Parts))
		for i, part := range execCtx.Message.Parts {
			log.Printf("  Part %d: Content Type=%T, Preview='%.50v'", i, part.Content, part.Content)
		}

		// 0. Initialize Task
		if !yield(a2a.NewSubmittedTask(execCtx, execCtx.Message), nil) {
			return
		}

		// 0.5 core.png Pause Gate: "Pause Hive Activity Immediately"
		if e.IsHivePaused() {
			ps := e.GetPauseState()
			pauseMsg := fmt.Sprintf("HIVE_PAUSED: Hive activity is currently paused due to an active integrity/security remediation (failed_agent=%s, reason=%s).", ps.FailedAgent, ps.Reason)
			log.Printf("Nefertiti: Rejecting task %s — %s", execCtx.TaskID, pauseMsg)
			_ = yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart(pauseMsg)), nil)
			_ = yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateFailed, nil), nil)
			return
		}

		// 1. JWT Verification & Callback URL Extraction
		authHeader := ""
		callbackURL := ""
		for _, part := range execCtx.Message.Parts {
			s := fmt.Sprint(part.Content)
			if strings.HasPrefix(s, "Bearer ") {
				authHeader = s
			} else if strings.Contains(s, "/callback") || strings.Contains(s, "HIVE_CALLBACK") {
				callbackURL = s
			}
		}

		// Also check Metadata for callback_url
		if callbackURL == "" {
			if val, ok := execCtx.Message.Metadata["callback_url"]; ok {
				callbackURL = fmt.Sprint(val)
			} else if val, ok := execCtx.Message.Metadata["callbackUrl"]; ok {
				callbackURL = fmt.Sprint(val)
			}
		}

		if authHeader == "" {
			log.Printf("Nefertiti: FATAL - Missing Authorization token. Rejecting request.")
			yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateFailed, nil), nil)
			return
		}

		tokenString := strings.TrimPrefix(authHeader, "Bearer ")
		var err error
		if e.verifyJWTFn != nil {
			_, err = e.verifyJWTFn(ctx, tokenString)
		} else {
			_, err = e.verifyJWT(ctx, tokenString)
		}
		if err != nil {
			log.Printf("Nefertiti: JWT Verification failed: %v", err)
			yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateFailed, nil), nil)
			return
		}
		log.Printf("Nefertiti: JWT Verified successfully.")

		// 2. Process all messages for keywords (User or Agent)
		isAgentSideCall := execCtx.Message.Role == a2a.MessageRoleAgent
		if isAgentSideCall {
			log.Printf("Nefertiti: Processing agent-to-agent delegation via Coordinator.")
		}

		// Save incoming message
		var msgContent string
		for _, part := range execCtx.Message.Parts {
			txt := part.Text()
			if txt != "" {
				msgContent += txt + " "
			} else {
				// Fallback for non-text parts (like Data parts that might contain tokens)
				contentStr := fmt.Sprint(part.Content)
				if !strings.HasPrefix(contentStr, "Bearer ") {
					msgContent += contentStr + " "
				}
			}
		}
		msgContent = strings.TrimSpace(msgContent)
		log.Printf("Nefertiti: Extracted query content: [%s]", msgContent)

		if e.Repo != nil {
			role := "user"
			if isAgentSideCall {
				role = "assistant_internal"
			}
			err := e.Repo.SaveMessage(execCtx.ContextID, string(execCtx.TaskID), role, strings.TrimSpace(msgContent))
			if err != nil {
				log.Printf("Nefertiti: Failed to save message: %v", err)
			}
		}

		var isFinished bool

		safeYield := func(evt a2a.Event, err error) bool {
			if isFinished {
				return false
			}
			// Skip empty artifact events to avoid protocol confusion
			if ae, ok := evt.(*a2a.TaskArtifactUpdateEvent); ok && len(ae.Artifact.Parts) == 0 {
				return true
			}
			res := yield(evt, err)
			if !res {
				isFinished = true
			}
			return res
		}

		// 2. Transition to Working
		if !safeYield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateWorking, nil), nil) {
			return
		}

		if isAgentSideCall {
			if strings.Contains(msgContent, "verified") || strings.Contains(msgContent, "Verifying findings") {
				log.Printf("Nefertiti: Subagent completion acknowledged. Terminating delegation loop.")
				isFinished = true
				return
			}
		}

		// 4. AI-Driven Intent Recognition via Tool Calling
		var messages []Message

		// Add System Prompt
		messages = append(messages, Message{
			Role:    "system",
			Content: "You are Nefertiti, the Queen of the Hive and lead Coordinator. Your role is to analyze user requests and delegate tasks to specialized sub-agents. ALWAYS use the 'delegate_to_agent' tool for ANY technical request (research, code, security, infrastructure). Return one clear conclusion per task — never append a second summary or contradict sub-agent results. If retrieval fails or records are missing, state what was accessed, what remains missing, and any verified partial results; supply a template only when explicitly requested.",
		})

		// Add History from Repo (Last 10 messages, truncated if too long)
		if e.Repo != nil {
			history, _ := e.Repo.GetHistory(execCtx.ContextID)

			// Take only last 10 messages to keep context window small
			if len(history) > 10 {
				history = history[len(history)-10:]
			}

			for _, h := range history {
				role := h.Role
				if role == "assistant_internal" {
					role = "assistant"
				}

				// Truncate overly long content (e.g. large code blocks)
				content := truncateContent(h.Content, 1000)
				messages = append(messages, Message{Role: role, Content: content})
			}
		}

		// Add Current Message
		messages = append(messages, Message{Role: "user", Content: msgContent})

		// Define Tools
		tools := []Tool{
			{
				Type: "function",
				Function: Function{
					Name:        "delegate_to_agent",
					Description: "Delegates a specific technical task to a specialized sub-agent.",
					Parameters: Parameters{
						Type: "object",
						Properties: map[string]Property{
							"agent_name": {
								Type:        "string",
								Description: "The name of the agent to call (Mustafa for Research, Jacque for Security, Andor for Infrastructure, CoderCrew for Code/Files).",
								Enum:        []string{"Mustafa", "Jacque", "Andor", "CoderCrew"},
							},
							"query": {
								Type:        "string",
								Description: "The specific question or request for the sub-agent.",
							},
						},
						Required: []string{"agent_name", "query"},
					},
				},
			},
		}

		log.Printf("Nefertiti: Calling Ollama for intent recognition...")
		options := map[string]interface{}{
			"num_ctx": 8192, // Increase context buffer
		}
		aiMsg, err := e.Ollama.Chat(messages, tools, options)
		if err != nil {
			log.Printf("Nefertiti: AI Intent recognition failed: %v. Falling back to keyword logic.", err)
			// (Optional: Implement fallback logic here or just fail)
			_ = yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart(fmt.Sprintf("AI Coordination Error: %v", err))), nil)
			yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateFailed, nil), nil)
			return
		}

		delegated := false
		delegationErrors := 0
		delegationCount := 0
		if len(aiMsg.ToolCalls) > 0 {
			for _, tc := range aiMsg.ToolCalls {
				if tc.Function.Name == "delegate_to_agent" {
					var args struct {
						AgentName string `json:"agent_name"`
						Query     string `json:"query"`
					}
					if err := json.Unmarshal(tc.Function.Arguments, &args); err != nil {
						log.Printf("Nefertiti: Failed to unmarshal tool arguments: %v", err)
						continue
					}

					delegated = true
					delegationCount++
					log.Printf("Nefertiti: AI Action - Delegating to %s with query: %s", args.AgentName, args.Query)

					var fullRes string
					if e.delegateFn != nil {
						fullRes, err = e.delegateFn(ctx, execCtx, args.AgentName, safeYield)
					} else {
						fullRes, err = e.delegateToSubagent(ctx, execCtx, args.AgentName, safeYield)
					}
					if err != nil {
						delegationErrors++
						e.handleDelegationError(execCtx, args.AgentName, err, safeYield)
					}
					// Store result in metadata without emitting a duplicate second summary message
					if fullRes != "" {
						if execCtx.Message.Metadata == nil {
							execCtx.Message.Metadata = make(map[string]interface{})
						}
						execCtx.Message.Metadata["final_result"] = fullRes
					}
				}
			}
		}

		// Emit a single conclusion: if a sub-agent already delivered the delegated response,
		// do NOT append a second Coordinator message or contradictory trailing summary.
		if !delegated {
			if strings.TrimSpace(aiMsg.Content) != "" {
				log.Printf("Nefertiti: AI Response - %s", aiMsg.Content)
				if e.Repo != nil {
					e.Repo.SaveMessage(execCtx.ContextID, string(execCtx.TaskID), "assistant", aiMsg.Content)
				}
				if !safeYield(a2a.NewMessageForTask(a2a.MessageRoleAgent, execCtx, a2a.NewTextPart(aiMsg.Content)), nil) {
					return
				}
			} else {
				defaultMsg := "I could not route this request to a specialist agent. Please clarify the target task or data source."
				_ = safeYield(a2a.NewMessageForTask(a2a.MessageRoleAgent, execCtx, a2a.NewTextPart(defaultMsg)), nil)
			}
		}

		// Emit clean terminal A2A status without appending a second/contradictory summary text
		if delegated && delegationCount > 0 && delegationErrors == delegationCount {
			_ = safeYield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateFailed, nil), nil)
		} else {
			_ = safeYield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateCompleted, nil), nil)
		}
		isFinished = true
	}
}

func (e *NefertitiExecutor) discoverAuthenticator(ctx context.Context) string {
	resolver, err := zeroconf.NewResolver(nil)
	if err != nil {
		return ""
	}

	entries := make(chan *zeroconf.ServiceEntry)
	go func() {
		err = resolver.Browse(ctx, "_a2a._tcp", "local.", entries)
		if err != nil {
			log.Printf("mDNS Browse error: %v", err)
		}
	}()

	timeout := time.After(5 * time.Second)
	for {
		select {
		case entry := <-entries:
			if strings.Contains(strings.ToLower(entry.Instance), "authenticator") {
				if len(entry.AddrIPv4) > 0 {
					return fmt.Sprintf("https://%s:%d", entry.AddrIPv4[0].String(), entry.Port)
				}
				if len(entry.AddrIPv6) > 0 {
					return fmt.Sprintf("https://[%s]:%d", entry.AddrIPv6[0].String(), entry.Port)
				}
				log.Printf("mDNS: Authenticator found but no addresses provided yet.")
			}
		case <-timeout:
			return ""
		case <-ctx.Done():
			return ""
		}
	}
}

func (e *NefertitiExecutor) verifyJWT(ctx context.Context, tokenString string) (*jwt.Token, error) {
	if e.authURLCache == "" {
		if e.Config.Authenticator != "" {
			url := e.Config.Authenticator
			if !strings.HasPrefix(url, "http") {
				url = "https://" + url
			}
			e.authURLCache = url
		} else {
			authURL := e.discoverAuthenticator(ctx)
			if authURL == "" {
				log.Println("Nefertiti: Authenticator not found via mDNS. Falling back to https://localhost:8183...")
				authURL = "https://localhost:8183"
			}
			e.authURLCache = authURL
		}
	}

	authURL := e.authURLCache
	cert, err := tls.LoadX509KeyPair(e.Config.Server.CertFile, e.Config.Server.KeyFile)
	if err != nil {
		return nil, fmt.Errorf("failed to load coordinator cert: %w", err)
	}
	caCert, err := os.ReadFile(e.Config.Server.CAFile)
	if err != nil {
		return nil, fmt.Errorf("failed to load CA cert: %w", err)
	}
	caCertPool := x509.NewCertPool()
	if !caCertPool.AppendCertsFromPEM(caCert) {
		return nil, fmt.Errorf("failed to parse CA cert")
	}

	client := &http.Client{
		Transport: &http.Transport{
			TLSClientConfig: &tls.Config{
				MinVersion:   tls.VersionTLS12,
				Certificates: []tls.Certificate{cert},
				RootCAs:      caCertPool,
			},
		},
	}
	resp, err := client.Get(authURL + "/jwks")
	if err != nil {
		return nil, fmt.Errorf("failed to fetch JWKS: %w", err)
	}
	defer resp.Body.Close()

	var jwks struct {
		Keys []map[string]interface{} `json:"keys"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&jwks); err != nil {
		return nil, fmt.Errorf("failed to decode JWKS: %w", err)
	}

	return jwt.Parse(tokenString, func(token *jwt.Token) (interface{}, error) {
		kid, _ := token.Header["kid"].(string)
		for _, key := range jwks.Keys {
			if key["kid"] == kid {
				nStr, _ := key["n"].(string)
				eStr, _ := key["e"].(string)
				nBytes, _ := base64.RawURLEncoding.DecodeString(nStr)
				eBytes, _ := base64.RawURLEncoding.DecodeString(eStr)
				pubKey := &rsa.PublicKey{
					N: new(big.Int).SetBytes(nBytes),
					E: int(new(big.Int).SetBytes(eBytes).Int64()),
				}
				return pubKey, nil
			}
		}
		return nil, fmt.Errorf("public key not found for kid: %s", kid)
	})
}

func (e *NefertitiExecutor) handleDelegationError(execCtx *a2asrv.ExecutorContext, agentName string, err error, yield func(a2a.Event, error) bool) {
	log.Printf("Nefertiti: Delegation error to %s: %v", agentName, err)
	errMsg := fmt.Sprintf("Warning: Delegation to %s failed: %v. Continuing with other tasks...", agentName, err)
	if e.Repo != nil {
		e.Repo.SaveMessage(execCtx.ContextID, string(execCtx.TaskID), "assistant", errMsg)
	}
	_ = yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart(errMsg)), nil)
	// We no longer yield TaskStateFailed here to allow sequential delegation to continue
}

func (e *NefertitiExecutor) discoverSubagent(ctx context.Context, agentName string) string {
	nameLower := strings.ToLower(agentName)

	// 1. Check Config Subagents first based on the actual models.go structure
	switch nameLower {
	case "mustafa":
		if e.Config.Coordinator.Subagents.Research != "" {
			return e.Config.Coordinator.Subagents.Research
		}
	case "jacque":
		if e.Config.Coordinator.Subagents.Security != "" {
			return e.Config.Coordinator.Subagents.Security
		}
	case "andor":
		if e.Config.Coordinator.Subagents.Infrastructure != "" {
			return e.Config.Coordinator.Subagents.Infrastructure
		}
	case "coder_crew", "codercrew":
		if e.Config.Coordinator.Subagents.CoderCrew != "" {
			return e.Config.Coordinator.Subagents.CoderCrew
		}
	}

	// 2. Hardcoded Fallbacks for local deployment if config fails
	switch nameLower {
	case "mustafa":
		return "https://localhost:8182"
	case "jacque":
		return "https://localhost:8185"
	case "andor":
		return "https://localhost:8184"
	case "codercrew", "coder_crew":
		return "https://localhost:8186"
	}

	// 3. Fallback to mDNS
	resolver, err := zeroconf.NewResolver(nil)
	if err != nil {
		return ""
	}

	entries := make(chan *zeroconf.ServiceEntry)
	go func() {
		err = resolver.Browse(ctx, "_a2a._tcp", "local.", entries)
		if err != nil {
			log.Printf("mDNS Browse error: %v", err)
		}
	}()

	timeout := time.After(2 * time.Second)
	for {
		select {
		case entry := <-entries:
			if strings.Contains(strings.ToLower(entry.Instance), nameLower) {
				if len(entry.AddrIPv4) > 0 {
					return fmt.Sprintf("https://%s:%d", entry.AddrIPv4[0].String(), entry.Port)
				}
				if len(entry.AddrIPv6) > 0 {
					return fmt.Sprintf("https://[%s]:%d", entry.AddrIPv6[0].String(), entry.Port)
				}
			}
		case <-timeout:
			return ""
		case <-ctx.Done():
			return ""
		}
	}
}

func (e *NefertitiExecutor) delegateToSubagent(ctx context.Context, execCtx *a2asrv.ExecutorContext, agentName string, yield func(a2a.Event, error) bool) (string, error) {
	cert, err := tls.LoadX509KeyPair(e.Config.Server.CertFile, e.Config.Server.KeyFile)
	if err != nil {
		return "", fmt.Errorf("failed to load coordinator cert: %w", err)
	}
	caCert, err := os.ReadFile(e.Config.Server.CAFile)
	if err != nil {
		return "", fmt.Errorf("failed to load CA cert: %w", err)
	}
	caCertPool := x509.NewCertPool()
	if !caCertPool.AppendCertsFromPEM(caCert) {
		return "", fmt.Errorf("failed to parse CA cert")
	}

	tlsConfig := &tls.Config{
		MinVersion:   tls.VersionTLS12,
		Certificates: []tls.Certificate{cert},
		RootCAs:      caCertPool,
	}
	httpClient := &http.Client{
		Transport: &http.Transport{
			TLSClientConfig: tlsConfig,
		},
		Timeout: 0,
	}

	// 1. Static Configuration Check (Priority)
	subagentURL := ""
	switch strings.ToLower(agentName) {
	case "mustafa":
		if e.Config.Coordinator.Subagents.Research != "" {
			subagentURL = e.Config.Coordinator.Subagents.Research
		}
	case "jacque":
		if e.Config.Coordinator.Subagents.Security != "" {
			subagentURL = e.Config.Coordinator.Subagents.Security
		}
	case "andor":
		if e.Config.Coordinator.Subagents.Infrastructure != "" {
			subagentURL = e.Config.Coordinator.Subagents.Infrastructure
		}
	case "coder_crew", "codercrew":
		if e.Config.Coordinator.Subagents.CoderCrew != "" {
			subagentURL = e.Config.Coordinator.Subagents.CoderCrew
		}
	}

	if subagentURL != "" {
		log.Printf("Nefertiti: Using static endpoint for %s from config: %s", agentName, subagentURL)
	} else {
		// 2. Dynamic Discovery (Fallback)
		if discovered := e.discoverSubagent(ctx, agentName); discovered != "" {
			subagentURL = discovered
			log.Printf("Nefertiti: Discovered %s via mDNS at %s", agentName, subagentURL)
		} else {
			// 3. Last Fallback (Defaults)
			switch strings.ToLower(agentName) {
			case "mustafa":
				subagentURL = "https://localhost:8182"
			case "jacque":
				subagentURL = "https://localhost:8185"
			case "andor":
				subagentURL = "https://localhost:8184"
			case "codercrew", "coder_crew":
				subagentURL = "https://localhost:8186"
			}
		}
	}

	if subagentURL != "" && !strings.HasPrefix(subagentURL, "http") {
		subagentURL = "https://" + subagentURL
	}

	log.Printf("Nefertiti: Connecting to sub-agent %s at %s", agentName, subagentURL)

	// Register delegated task with Hive Integrity Monitor (core.png: Agents Execute Tasks -> Hive Integrity Monitor)
	procID := fmt.Sprintf("coord-%s-%s", string(execCtx.TaskID), strings.ToLower(agentName))
	e.postHiveMonitorEvent(httpClient, "/processes/register", map[string]interface{}{
		"id":                procID,
		"name":              fmt.Sprintf("Coordinator delegation to %s", agentName),
		"target_agent":      strings.ToLower(agentName),
		"trigger_source":    string(redundancy.TriggerTier3Request),
		"stall_timeout_sec": 60,
		"max_duration_sec":  600,
	})

	// Maintain mid-task heartbeats so normal long-running subagent streams (>10s) never false-stall
	hbCtx, hbCancel := context.WithCancel(ctx)
	defer hbCancel()
	var chunksReceived int64
	var lastChunkUnix int64
	atomic.StoreInt64(&lastChunkUnix, time.Now().Unix())
	go func() {
		ticker := time.NewTicker(15 * time.Second)
		defer ticker.Stop()
		for {
			select {
			case <-hbCtx.Done():
				return
			case <-ticker.C:
				idleSec := time.Now().Unix() - atomic.LoadInt64(&lastChunkUnix)
				e.postHiveMonitorEvent(httpClient, "/processes/heartbeat", map[string]interface{}{
					"id": procID,
					"metadata": map[string]interface{}{
						"stage":           "streaming",
						"chunks_received": atomic.LoadInt64(&chunksReceived),
						"idle_seconds":    idleSec,
					},
				})
			}
		}
	}()

	endpoint := &a2a.AgentInterface{
		URL:             subagentURL,
		ProtocolBinding: a2a.TransportProtocolHTTPJSON,
		ProtocolVersion: a2a.Version,
	}

	client, err := a2aclient.NewFromEndpoints(ctx, []*a2a.AgentInterface{endpoint}, a2aclient.WithRESTTransport(httpClient))
	if err != nil {
		e.postHiveMonitorEvent(httpClient, "/processes/error", map[string]interface{}{
			"id":           procID,
			"target_agent": strings.ToLower(agentName),
			"error":        err.Error(),
		})
		return "", err
	}
	defer client.Destroy()

	var parts []*a2a.Part
	token := ""
	callbackURL := ""

	for _, p := range execCtx.Message.Parts {
		s := p.Text()
		if s == "" {
			s = fmt.Sprint(p.Content)
		}

		if strings.HasPrefix(s, "Bearer ") {
			token = s
		} else if strings.Contains(s, "/callback") || strings.Contains(s, "HIVE_CALLBACK") {
			callbackURL = s
		}
	}

	if callbackURL == "" {
		if val, ok := execCtx.Message.Metadata["callback_url"]; ok {
			callbackURL = fmt.Sprint(val)
		} else if val, ok := execCtx.Message.Metadata["callbackUrl"]; ok {
			callbackURL = fmt.Sprint(val)
		}
	}

	if e.Repo != nil {
		if history, err := e.Repo.GetHistory(execCtx.ContextID); err == nil && len(history) > 0 {
			if historyBytes, err := json.Marshal(history); err == nil {
				historyPart := a2a.NewTextPart(string(historyBytes))
				historyPart.MediaType = "application/vnd.nefertiti.history+json"
				parts = append(parts, historyPart)
			}
		}
	}
	parts = append(parts, execCtx.Message.Parts...)

	req := &a2a.SendMessageRequest{
		Message: &a2a.Message{
			ID:        a2a.NewMessageID(),
			Role:      a2a.MessageRoleUser,
			ContextID: execCtx.ContextID,
			Parts:     parts,
			Metadata:  execCtx.Message.Metadata,
		},
	}

	fullResponse := ""
	for event, err := range client.SendStreamingMessage(ctx, req) {
		if err != nil {
			e.postHiveMonitorEvent(httpClient, "/processes/error", map[string]interface{}{
				"id":           procID,
				"target_agent": strings.ToLower(agentName),
				"error":        err.Error(),
			})
			return "", err
		}

		switch v := event.(type) {
		case *a2a.Task:
			atomic.StoreInt64(&lastChunkUnix, time.Now().Unix())
			continue
		case *a2a.Message:
			atomic.AddInt64(&chunksReceived, 1)
			atomic.StoreInt64(&lastChunkUnix, time.Now().Unix())
			var outMsg string
			for _, p := range v.Parts {
				s := p.Text()
				if s != "" {
					outMsg += s + "\n"
					fullResponse += s
				}
			}
			if e.Repo != nil && outMsg != "" {
				e.Repo.SaveMessage(execCtx.ContextID, string(execCtx.TaskID), "assistant", strings.TrimSpace(outMsg))
			}
			if !yield(a2a.NewArtifactEvent(execCtx, v.Parts...), nil) {
				e.postHiveMonitorEvent(httpClient, "/processes/complete", map[string]interface{}{"id": procID})
				return "", nil
			}
		case *a2a.TaskArtifactUpdateEvent:
			atomic.AddInt64(&chunksReceived, 1)
			atomic.StoreInt64(&lastChunkUnix, time.Now().Unix())
			for _, p := range v.Artifact.Parts {
				s := p.Text()
				if s != "" {
					fullResponse += s
				}
			}
			if !yield(a2a.NewArtifactEvent(execCtx, v.Artifact.Parts...), nil) {
				e.postHiveMonitorEvent(httpClient, "/processes/complete", map[string]interface{}{"id": procID})
				return "", nil
			}
		case *a2a.TaskStatusUpdateEvent:
			atomic.StoreInt64(&lastChunkUnix, time.Now().Unix())
			if v.Status.State == a2a.TaskStateCompleted {
				log.Printf("Nefertiti: Sub-agent signaled completion. Exiting stream.")
				e.postHiveMonitorEvent(httpClient, "/processes/complete", map[string]interface{}{"id": procID})
				return fullResponse, nil
			}
			if v.Status.State == a2a.TaskStateFailed {
				e.postHiveMonitorEvent(httpClient, "/processes/error", map[string]interface{}{
					"id":           procID,
					"target_agent": strings.ToLower(agentName),
					"error":        "subagent returned TaskStateFailed",
				})
				return "", fmt.Errorf("subagent %s returned TaskStateFailed", agentName)
			}
			if v.Status.Message != nil {
				for _, p := range v.Status.Message.Parts {
					s := p.Text()
					if s != "" {
						fullResponse += s
					}
				}
				if !yield(a2a.NewArtifactEvent(execCtx, v.Status.Message.Parts...), nil) {
					e.postHiveMonitorEvent(httpClient, "/processes/complete", map[string]interface{}{"id": procID})
					return "", nil
				}
			}
		}
	}

	e.postHiveMonitorEvent(httpClient, "/processes/complete", map[string]interface{}{"id": procID})
	log.Printf("Nefertiti: Out of delegation stream. callbackURL='%s', fullResponseLength=%d", callbackURL, len(fullResponse))

	if callbackURL != "" {
		e.postToCallback(ctx, callbackURL, execCtx.ContextID, string(execCtx.TaskID), fullResponse, token)
	}

	return fullResponse, nil
}

// validateCallbackURL enforces an explicit host allowlist on callback URLs to prevent
// SSRF and Authorization Bearer token exfiltration to arbitrary attacker-controlled hosts.
func validateCallbackURL(rawURL string) error {
	trimmed := strings.TrimSpace(rawURL)
	if trimmed == "" {
		return fmt.Errorf("empty callback URL")
	}
	parsed, err := url.Parse(trimmed)
	if err != nil {
		return fmt.Errorf("invalid callback URL: %w", err)
	}
	if parsed.Scheme != "http" && parsed.Scheme != "https" {
		return fmt.Errorf("unsupported callback URL scheme: %s", parsed.Scheme)
	}
	if parsed.User != nil {
		return fmt.Errorf("callback URL must not include embedded credentials")
	}
	host := strings.ToLower(strings.TrimSpace(parsed.Hostname()))
	if host == "" {
		return fmt.Errorf("callback URL missing host")
	}

	allowedHosts := map[string]bool{
		"localhost": true,
		"127.0.0.1": true,
		"::1":       true,
	}

	// Include host from configured HIVE_CALLBACK_URL / HIVE_BASE_URL if set
	for _, envName := range []string{"HIVE_CALLBACK_URL", "HIVE_BASE_URL"} {
		if raw := strings.TrimSpace(os.Getenv(envName)); raw != "" {
			if envURL, parseErr := url.Parse(raw); parseErr == nil {
				if h := strings.ToLower(strings.TrimSpace(envURL.Hostname())); h != "" {
					allowedHosts[h] = true
				}
			}
		}
	}

	// Include explicit ALLOWED_CALLBACK_HOSTS (comma-separated hostnames or IPs)
	if extra := strings.TrimSpace(os.Getenv("ALLOWED_CALLBACK_HOSTS")); extra != "" {
		for _, entry := range strings.Split(extra, ",") {
			h := strings.ToLower(strings.TrimSpace(entry))
			if h == "" {
				continue
			}
			// Strip optional port if user entered host:port
			if splitHost, _, splitErr := net.SplitHostPort(h); splitErr == nil {
				h = strings.Trim(splitHost, "[]")
			} else {
				h = strings.Trim(h, "[]")
			}
			if h != "" {
				allowedHosts[h] = true
			}
		}
	}

	if !allowedHosts[host] {
		return fmt.Errorf("callback host %q is not in ALLOWED_CALLBACK_HOSTS", host)
	}
	return nil
}

func (e *NefertitiExecutor) postToCallback(ctx context.Context, callbackURL string, contextID string, taskID string, content string, token string) {
	if callbackURL == "" {
		return
	}
	if err := validateCallbackURL(callbackURL); err != nil {
		log.Printf("Nefertiti: Blocked untrusted callback URL %q: %v", callbackURL, err)
		return
	}

	log.Printf("Nefertiti: Posting results to callback URL: %s", callbackURL)

	payload := map[string]interface{}{
		"context_id": contextID,
		"task_id":    taskID,
		"content":    content,
		"status":     "completed",
		"timestamp":  time.Now().Format(time.RFC3339),
	}

	data, err := json.Marshal(payload)
	if err != nil {
		log.Printf("Nefertiti: Failed to marshal callback payload: %v", err)
		return
	}

	req, err := http.NewRequestWithContext(ctx, "POST", callbackURL, strings.NewReader(string(data)))
	if err != nil {
		log.Printf("Nefertiti: Failed to create callback request: %v", err)
		return
	}

	req.Header.Set("Content-Type", "application/json")
	if token != "" {
		if !strings.HasPrefix(token, "Bearer ") {
			token = "Bearer " + token
		}
		req.Header.Set("Authorization", token)
	}

	client := &http.Client{Timeout: 10 * time.Second}
	resp, err := client.Do(req)
	if err != nil {
		log.Printf("Nefertiti: Callback POST failed: %v", err)
		return
	}
	defer resp.Body.Close()

	if resp.StatusCode >= 300 {
		log.Printf("Nefertiti: Callback returned status %d", resp.StatusCode)
	} else {
		log.Printf("Nefertiti: Callback successful.")
	}
}

// Cancel handles the cancellation of an A2A task.
func (e *NefertitiExecutor) Cancel(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	return func(yield func(a2a.Event, error) bool) {
		log.Printf("Nefertiti: Cancellation requested for Task ID: %s", execCtx.TaskID)
		msg := a2a.NewMessageForTask(a2a.MessageRoleAgent, execCtx, a2a.NewTextPart(fmt.Sprintf("Nefertiti: Task %s cancellation confirmed.", execCtx.TaskID)))
		if !yield(msg, nil) {
			return
		}
		yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateCanceled, nil), nil)
	}
}

// NefertitiCardProducer implements a2asrv.ExtendedAgentCardProducer.
type NefertitiCardProducer struct{}

func (p *NefertitiCardProducer) ExtendedCard(ctx context.Context, req *a2a.GetExtendedAgentCardRequest) (*a2a.AgentCard, error) {
	return &a2a.AgentCard{
		Name:        "Nefertiti Coordinator",
		Description: "Main orchestrator for Nefertiti agentic system.",
		Capabilities: a2a.AgentCapabilities{
			Streaming:         true,
			ExtendedAgentCard: true,
		},
		Skills: []a2a.AgentSkill{
			{
				ID:          "orchestration",
				Name:        "Orchestration",
				Description: "Routes user requests to specialized sub-agents and manages complex task lifecycles.",
				Tags:        []string{"orchestration", "routing"},
			},
			{
				ID:          "delegation",
				Name:        "Delegation",
				Description: "Collaborates with other agents by delegating sub-tasks and synthesizing results.",
				Tags:        []string{"collaboration", "delegation"},
			},
		},
		SupportedInterfaces: []*a2a.AgentInterface{
			{
				URL:             "https://localhost:8181",
				ProtocolBinding: a2a.TransportProtocolHTTPJSON,
				ProtocolVersion: a2a.Version,
			},
		},
	}, nil
}

// truncateContent limits a string to maxLen by keeping the start and end.
func truncateContent(content string, maxLen int) string {
	if len(content) <= maxLen {
		return content
	}
	half := maxLen / 2
	return content[:half] + "\n\n[...] (Content truncated for context safety) [...]\n\n" + content[len(content)-half:]
}
