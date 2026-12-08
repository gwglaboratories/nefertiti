package services

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2asrv"
	"github.com/golang-jwt/jwt/v5"

	"agents/coordinator/models"
)

func collectTextAndStates(t *testing.T, exec *NefertitiExecutor, prompt string) ([]string, []a2a.TaskState) {
	t.Helper()
	execCtx := &a2asrv.ExecutorContext{
		TaskID:    a2a.TaskID("task-single-conclusion"),
		ContextID: "ctx-single-conclusion",
		Message: &a2a.Message{
			ID:        a2a.NewMessageID(),
			Role:      a2a.MessageRoleUser,
			ContextID: "ctx-single-conclusion",
			Parts: []*a2a.Part{
				a2a.NewTextPart("Bearer test-jwt"),
				a2a.NewTextPart(prompt),
			},
			Metadata: map[string]interface{}{},
		},
	}

	var texts []string
	var states []a2a.TaskState
	for evt, err := range exec.Execute(context.Background(), execCtx) {
		if err != nil {
			t.Fatalf("unexpected execute error: %v", err)
		}
		switch v := evt.(type) {
		case *a2a.TaskArtifactUpdateEvent:
			for _, p := range v.Artifact.Parts {
				if s := strings.TrimSpace(p.Text()); s != "" {
					texts = append(texts, s)
				}
			}
		case *a2a.Message:
			for _, p := range v.Parts {
				if s := strings.TrimSpace(p.Text()); s != "" {
					texts = append(texts, s)
				}
			}
		case *a2a.TaskStatusUpdateEvent:
			states = append(states, v.Status.State)
		}
	}
	return texts, states
}

func TestCoordinatorExecute_DelegationReturnsSingleConclusionWithoutContradictorySummary(t *testing.T) {
	ollamaSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		_ = json.NewEncoder(w).Encode(ChatResponse{
			Message: Message{
				Role:    "assistant",
				Content: "", // Standard tool-call response with empty text content
				ToolCalls: []ToolCall{
					{
						Function: FunctionCall{
							Name:      "delegate_to_agent",
							Arguments: json.RawMessage(`{"agent_name":"Mustafa","query":"Retrieve Q3 procurement records"}`),
						},
					},
				},
			},
			Done: true,
		})
	}))
	defer ollamaSrv.Close()

	subagentReply := "Checked Research API and project workspace; procurement records for Q3 were not found. Verified partial results: none."
	exec := &NefertitiExecutor{
		Config: &models.Config{},
		Ollama: NewOllamaClient("", ollamaSrv.URL, "test-model"),
		verifyJWTFn: func(ctx context.Context, tokenString string) (*jwt.Token, error) {
			return &jwt.Token{Valid: true}, nil
		},
		delegateFn: func(ctx context.Context, execCtx *a2asrv.ExecutorContext, agentName string, yield func(a2a.Event, error) bool) (string, error) {
			yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart(subagentReply)), nil)
			return subagentReply, nil
		},
	}

	texts, states := collectTextAndStates(t, exec, "Retrieve Q3 procurement records")

	if len(texts) != 1 || texts[0] != subagentReply {
		t.Fatalf("expected exactly 1 sub-agent conclusion with no appended summary, got %d texts: %#v", len(texts), texts)
	}
	joined := strings.Join(texts, "\n")
	for _, forbidden := range []string{"couldn't determine the best agent", "Task completed successfully"} {
		if strings.Contains(joined, forbidden) {
			t.Fatalf("found contradictory/duplicate trailing message %q in output: %q", forbidden, joined)
		}
	}
	if len(states) == 0 || states[len(states)-1] != a2a.TaskStateCompleted {
		t.Fatalf("expected terminal TaskStateCompleted, got %v", states)
	}
}

func TestCoordinatorExecute_DelegationFailureEmitsTaskStateFailedNotSuccessSummary(t *testing.T) {
	ollamaSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		_ = json.NewEncoder(w).Encode(ChatResponse{
			Message: Message{
				Role: "assistant",
				ToolCalls: []ToolCall{
					{
						Function: FunctionCall{
							Name:      "delegate_to_agent",
							Arguments: json.RawMessage(`{"agent_name":"Mustafa","query":"Fetch procurement records"}`),
						},
					},
				},
			},
			Done: true,
		})
	}))
	defer ollamaSrv.Close()

	exec := &NefertitiExecutor{
		Config: &models.Config{},
		Ollama: NewOllamaClient("", ollamaSrv.URL, "test-model"),
		verifyJWTFn: func(ctx context.Context, tokenString string) (*jwt.Token, error) {
			return &jwt.Token{Valid: true}, nil
		},
		delegateFn: func(ctx context.Context, execCtx *a2asrv.ExecutorContext, agentName string, yield func(a2a.Event, error) bool) (string, error) {
			return "", fmt.Errorf("research subagent unreachable")
		},
	}

	texts, states := collectTextAndStates(t, exec, "Fetch procurement records")
	joined := strings.Join(texts, "\n")
	if strings.Contains(joined, "Task completed successfully") {
		t.Fatalf("must not emit contradictory 'Task completed successfully' after delegation failure: %q", joined)
	}
	if len(states) == 0 || states[len(states)-1] != a2a.TaskStateFailed {
		t.Fatalf("expected terminal TaskStateFailed when all delegations failed, got %v", states)
	}
}

func TestCoordinatorExecute_DirectAnswerReturnsSingleConclusion(t *testing.T) {
	ollamaSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		_ = json.NewEncoder(w).Encode(ChatResponse{
			Message: Message{
				Role:    "assistant",
				Content: "Direct single answer.",
			},
			Done: true,
		})
	}))
	defer ollamaSrv.Close()

	exec := &NefertitiExecutor{
		Config: &models.Config{},
		Ollama: NewOllamaClient("", ollamaSrv.URL, "test-model"),
		verifyJWTFn: func(ctx context.Context, tokenString string) (*jwt.Token, error) {
			return &jwt.Token{Valid: true}, nil
		},
	}

	texts, states := collectTextAndStates(t, exec, "Simple question")
	if len(texts) != 1 || texts[0] != "Direct single answer." {
		t.Fatalf("expected single direct answer without duplicate trailing status, got %#v", texts)
	}
	if len(states) == 0 || states[len(states)-1] != a2a.TaskStateCompleted {
		t.Fatalf("expected terminal TaskStateCompleted, got %v", states)
	}
}

func TestValidateCallbackURL_BlocksUntrustedHostsAndAllowsAllowlist(t *testing.T) {
	t.Setenv("ALLOWED_CALLBACK_HOSTS", "callback.nefertiti.ai,100.117.87.65:42617")
	t.Setenv("HIVE_CALLBACK_URL", "https://hive.nefertitiai.com/api/hive/callback")

	allowed := []string{
		"http://localhost:42617/api/callback",
		"http://127.0.0.1:3333/cb",
		"https://callback.nefertiti.ai/hook",
		"https://100.117.87.65:42617/cb",
		"https://hive.nefertitiai.com/api/hive/callback",
	}
	for _, u := range allowed {
		if err := validateCallbackURL(u); err != nil {
			t.Fatalf("expected %q to be allowed, got error: %v", u, err)
		}
	}

	blocked := []string{
		"",
		"http://169.254.169.254/latest/meta-data/",
		"https://evil.attacker.example/steal-jwt",
		"file:///etc/passwd",
		"ftp://localhost/file",
		"http://user:pass@localhost:42617/cb",
	}
	for _, u := range blocked {
		if err := validateCallbackURL(u); err == nil {
			t.Fatalf("expected %q to be blocked by SSRF allowlist, but it was allowed", u)
		}
	}
}

func TestOllamaClient_OpenRouterEnforcesZDRAndNormalizesToolCallArgs(t *testing.T) {
	var gotPath string
	var gotAuth string
	var gotBody map[string]interface{}

	orSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotPath = r.URL.Path
		gotAuth = r.Header.Get("Authorization")
		if err := json.NewDecoder(r.Body).Decode(&gotBody); err != nil {
			t.Errorf("failed to decode OpenRouter request body: %v", err)
		}

		// Standard OpenRouter/OpenAI response where function.arguments is a JSON-encoded string.
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{
			"choices": [{
				"message": {
					"role": "assistant",
					"content": "",
					"tool_calls": [{
						"id": "call_1",
						"type": "function",
						"function": {
							"name": "delegate_to_agent",
							"arguments": "{\"agent_name\":\"Mustafa\",\"query\":\"Check ZDR policy\"}"
						}
					}]
				}
			}]
		}`))
	}))
	defer orSrv.Close()

	client := NewOllamaClient("test-or-key", orSrv.URL+"/api/v1", "openai/gpt-oss-safeguard-20b")
	client.IsOpenRouter = true

	msg, err := client.Chat([]Message{{Role: "user", Content: "Check ZDR policy"}}, nil, nil)
	if err != nil {
		t.Fatalf("OpenRouter Chat returned error: %v", err)
	}

	if gotPath != "/api/v1/chat/completions" {
		t.Fatalf("expected OpenRouter path /api/v1/chat/completions, got %q", gotPath)
	}
	if gotAuth != "Bearer test-or-key" {
		t.Fatalf("expected Bearer authorization header, got %q", gotAuth)
	}

	provider, ok := gotBody["provider"].(map[string]interface{})
	if !ok {
		t.Fatalf("expected provider object in OpenRouter payload, got %#v", gotBody["provider"])
	}
	if zdr, ok := provider["zdr"].(bool); !ok || !zdr {
		t.Fatalf("expected provider.zdr=true in OpenRouter payload, got %#v", provider["zdr"])
	}

	if len(msg.ToolCalls) != 1 || msg.ToolCalls[0].Function.Name != "delegate_to_agent" {
		t.Fatalf("expected 1 delegate_to_agent tool call, got %#v", msg.ToolCalls)
	}
	var parsedArgs struct {
		AgentName string `json:"agent_name"`
		Query     string `json:"query"`
	}
	if err := json.Unmarshal(msg.ToolCalls[0].Function.Arguments, &parsedArgs); err != nil {
		t.Fatalf("failed to unmarshal normalized tool arguments (%s): %v", string(msg.ToolCalls[0].Function.Arguments), err)
	}
	if parsedArgs.AgentName != "Mustafa" || parsedArgs.Query != "Check ZDR policy" {
		t.Fatalf("unexpected parsed tool args: %+v", parsedArgs)
	}
}

func TestOllamaClient_OpenRouterFallsBackToLocalOllama(t *testing.T) {
	orSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Error(w, `{"error":"insufficient credits"}`, http.StatusPaymentRequired)
	}))
	defer orSrv.Close()

	var fallbackPath string
	var fallbackModel string
	localSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		fallbackPath = r.URL.Path
		var req ChatRequest
		_ = json.NewDecoder(r.Body).Decode(&req)
		fallbackModel = req.Model
		_ = json.NewEncoder(w).Encode(ChatResponse{
			Message: Message{
				Role:    "assistant",
				Content: "Fallback response from local Ollama",
			},
			Done: true,
		})
	}))
	defer localSrv.Close()

	client := NewOllamaClient("test-or-key", orSrv.URL+"/api/v1", "openai/gpt-oss-safeguard-20b")
	client.IsOpenRouter = true
	client.FallbackURL = localSrv.URL
	client.FallbackModel = "gemma4:e2b"

	msg, err := client.Chat([]Message{{Role: "user", Content: "Hello"}}, nil, nil)
	if err != nil {
		t.Fatalf("expected fallback to succeed, got error: %v", err)
	}
	if fallbackPath != "/api/chat" {
		t.Fatalf("expected local fallback path /api/chat, got %q", fallbackPath)
	}
	if fallbackModel != "gemma4:e2b" {
		t.Fatalf("expected fallback model gemma4:e2b, got %q", fallbackModel)
	}
	if msg.Content != "Fallback response from local Ollama" {
		t.Fatalf("unexpected fallback message content: %q", msg.Content)
	}
}

func TestNewCoreService_ProductionConfiguresOpenRouterZDRClient(t *testing.T) {
	cfg := &models.Config{}
	cfg.LLM.Mode = "production"
	cfg.LLM.OpenRouter.APIKey = "sk-or-test"
	cfg.LLM.OpenRouter.URL = "https://openrouter.ai/api/v1"
	cfg.LLM.OpenRouter.Model = "openai/gpt-oss-safeguard-20b"
	cfg.LLM.OpenRouter.FallbackURL = "http://127.0.0.1:11434"
	cfg.LLM.OpenRouter.FallbackModel = "gemma4:e2b"

	exec := NewCoreService(cfg, nil)
	if !exec.Ollama.IsOpenRouter {
		t.Fatalf("expected IsOpenRouter=true in production mode")
	}
	if exec.Ollama.FallbackURL != "http://127.0.0.1:11434" {
		t.Fatalf("expected FallbackURL to be wired, got %q", exec.Ollama.FallbackURL)
	}
	if exec.Ollama.FallbackModel != "gemma4:e2b" {
		t.Fatalf("expected FallbackModel to be wired, got %q", exec.Ollama.FallbackModel)
	}
}
