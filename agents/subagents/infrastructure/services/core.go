package services

import (
	"context"
	"encoding/json"
	"fmt"
	"iter"
	"log"
	"net/http"
	"strings"
	"time"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2asrv"
	"agents/subagents/infrastructure/api"
)

const SystemPrompt = `You are Andor, an Infrastructure Agent. Provide practical, efficiency-minded guidance on cloud architecture and system reliability.`

type InfrastructureCore struct {
	Ollama      *OllamaClient
	Coordinator *api.CoordinatorClient
	Model       string
}

func NewInfrastructureCore(ollama *OllamaClient, coordinator *api.CoordinatorClient, model string) *InfrastructureCore {
	if model == "" {
		model = "gemma4:e2b"
	}
	return &InfrastructureCore{
		Ollama:      ollama,
		Coordinator: coordinator,
		Model:       model,
	}
}

func (c *InfrastructureCore) postToCallback(ctx context.Context, callbackURL string, contextID string, taskID string, content string, token string) {
	if callbackURL == "" {
		return
	}

	log.Printf("Andor: Posting results to callback URL: %s", callbackURL)

	payload := map[string]interface{}{
		"context_id": contextID,
		"task_id":    taskID,
		"content":    content,
		"status":     "completed",
		"timestamp":  time.Now().Format(time.RFC3339),
	}

	data, err := json.Marshal(payload)
	if err != nil {
		log.Printf("Andor: Failed to marshal callback payload: %v", err)
		return
	}

	req, err := http.NewRequestWithContext(ctx, "POST", callbackURL, strings.NewReader(string(data)))
	if err != nil {
		log.Printf("Andor: Failed to create callback request: %v", err)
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
		log.Printf("Andor: Callback POST failed: %v", err)
		return
	}
	defer resp.Body.Close()

	if resp.StatusCode >= 300 {
		log.Printf("Andor: Callback returned status %d", resp.StatusCode)
	} else {
		log.Printf("Andor: Callback successful.")
	}
}

func (c *InfrastructureCore) Execute(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	return func(yield func(a2a.Event, error) bool) {
		taskMsg := execCtx.Message
		if taskMsg == nil || len(taskMsg.Parts) == 0 {
			return
		}

		if !yield(a2a.NewSubmittedTask(execCtx, taskMsg), nil) {
			return
		}
		if !yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateWorking, nil), nil) {
			return
		}

		token := ""
		var prompt string
		var history []Message
		callbackURL := ""

		for _, p := range taskMsg.Parts {
			s := fmt.Sprint(p.Content)
			if strings.HasPrefix(s, "Bearer ") {
				token = s
			} else if strings.Contains(s, "/callback") || strings.Contains(s, "HIVE_CALLBACK") {
				callbackURL = s
			} else if p.MediaType == "application/vnd.nefertiti.history+json" {
				var histMsgs []struct {
					Role    string
					Content string
				}
				if err := json.Unmarshal([]byte(p.Text()), &histMsgs); err == nil {
					for _, hm := range histMsgs {
						role := hm.Role
						if role != "user" && role != "system" && role != "assistant" {
							role = "assistant"
						}
						history = append(history, Message{Role: role, Content: hm.Content})
					}
				}
			} else if prompt == "" {
				prompt = s
			}
		}

		// Also check Metadata for callback_url
		if callbackURL == "" && taskMsg.Metadata != nil {
			if val, ok := taskMsg.Metadata["callback_url"]; ok {
				callbackURL = fmt.Sprint(val)
			}
		}

		if prompt == "" {
			prompt = "Analyze system infrastructure requirements."
		}

		history = append([]Message{{Role: "system", Content: SystemPrompt}}, history...)

		if !yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart("Andor is initiating infrastructure architecture review...")), nil) {
			return
		}

		// Ensure the latest prompt is always at the end of the history
		history = append(history, Message{Role: "user", Content: prompt})

		resCh, errCh := c.Ollama.StreamChat(c.Model, history)
		
		fullResponse := ""
		for resCh != nil || errCh != nil {
			select {
			case chunk, ok := <-resCh:
				if !ok {
					resCh = nil
					continue
				}
				fullResponse += chunk
				if !yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart(chunk)), nil) {
					return
				}
			case err, ok := <-errCh:
				if !ok {
					errCh = nil
					continue
				}
				log.Printf("Andor: Ollama error: %v", err)
				_ = yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart("Andor: Ollama error: "+err.Error())), nil)
				return
			case <-ctx.Done():
				return
			}
		}

		// Optional: Verify findings with Coordinator
		if c.Coordinator != nil {
			if err := c.Coordinator.VerifyFindings(ctx, execCtx.ContextID, "Andor: Infrastructure review complete and verified.", token); err != nil {
				log.Printf("Andor: Coordinator verification failed: %v", err)
			}
		}

		// Trigger callback if present (moved inside the execution function)
		if callbackURL != "" {
			c.postToCallback(ctx, callbackURL, execCtx.ContextID, string(execCtx.TaskID), fullResponse, token)
		}

		// Final terminal state (Pure Artifact Mode - No final Message yield)
		yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateCompleted, nil), nil)
	}
}
