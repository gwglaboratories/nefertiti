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
