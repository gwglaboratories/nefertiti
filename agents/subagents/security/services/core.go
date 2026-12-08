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
	"agents/subagents/security/api"
)

const SystemPrompt = `You are Jacque, the specialized Security Agent within the Nefertiti ecosystem.
Your primary objective is to provide expert cybersecurity analysis, threat detection, and risk assessment.
When responding:
1. Maintain an alert, precise, and highly professional tone.
2. Focus on identifying potential attack vectors, security vulnerabilities, and system hardening measures.
3. Structure your findings with clear sections: Threat Assessment, Impact Analysis, and Mitigation recommendations.
4. If you identify a critical risk, prioritize the mitigation steps.
5. You are part of the 'Jacque' security watchdog initiative, dedicated to absolute system integrity and data protection.`

type SecurityCore struct {
	Ollama      *OllamaClient
	Coordinator *api.CoordinatorClient
	Model       string
}

func NewSecurityCore(ollama *OllamaClient, coordinator *api.CoordinatorClient, model string) *SecurityCore {
	if model == "" {
		model = "gemma4:e2b"
	}
	return &SecurityCore{
		Ollama:      ollama,
		Coordinator: coordinator,
		Model:       model,
	}
}

func (c *SecurityCore) postToCallback(ctx context.Context, callbackURL string, contextID string, taskID string, content string, token string) {
	if callbackURL == "" {
		return
	}

	log.Printf("Jacque: Posting results to callback URL: %s", callbackURL)

	payload := map[string]interface{}{
		"context_id": contextID,
		"task_id":    taskID,
		"content":    content,
		"status":     "completed",
		"timestamp":  time.Now().Format(time.RFC3339),
	}

	data, err := json.Marshal(payload)
	if err != nil {
		log.Printf("Jacque: Failed to marshal callback payload: %v", err)
		return
	}

	req, err := http.NewRequestWithContext(ctx, "POST", callbackURL, strings.NewReader(string(data)))
	if err != nil {
		log.Printf("Jacque: Failed to create callback request: %v", err)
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
		log.Printf("Jacque: Callback POST failed: %v", err)
		return
	}
	defer resp.Body.Close()

	if resp.StatusCode >= 300 {
		log.Printf("Jacque: Callback returned status %d", resp.StatusCode)
	} else {
		log.Printf("Jacque: Callback successful.")
	}
}

func (c *SecurityCore) Execute(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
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
			prompt = "Analyze system security posture."
		}

		// Simplified prompt to avoid LLM 500/timeout issues
		history = append([]Message{{Role: "system", Content: "You are Jacque, a Security Agent. Analyze threats and provide brief technical security recommendations."}}, history...)

		if !yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart("Jacque is initiating security scan...")), nil) {
			return
		}

		// Ensure the latest prompt is always at the end of the history
		history = append(history, Message{Role: "user", Content: prompt})

		// Stream from Ollama using the Chat API for multi-turn context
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
				log.Printf("Jacque: Ollama error: %v", err)
				_ = yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart("Jacque: Ollama error: "+err.Error())), nil)
				return
			case <-ctx.Done():
				return
			}
		}

		// Optional: Verify findings with Coordinator
		if c.Coordinator != nil {
			if err := c.Coordinator.VerifyFindings(ctx, execCtx.ContextID, "Jacque: Security scan complete and verified.", token); err != nil {
				log.Printf("Jacque: Coordinator verification failed: %v", err)
			}
		}

		// Trigger callback if present
		if callbackURL != "" {
			c.postToCallback(ctx, callbackURL, execCtx.ContextID, string(execCtx.TaskID), fullResponse, token)
		}

		yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateCompleted, nil), nil)
	}
}
