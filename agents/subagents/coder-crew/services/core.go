package services

import (
	"context"
	"encoding/json"
	"fmt"
	"iter"
	"log"
	"net/http"
	"regexp"
	"strings"
	"time"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2asrv"
	"github.com/google/uuid"

	"agents/subagents/coder-crew/api"
)

const SystemPrompt = `You are the Coder Crew agent, a specialized tool for generating, testing, and packaging code. 

CRITICAL INSTRUCTIONS:
1. ONLY utilize the 'File: [filename]' prefix and triple-backtick blocks for actual source code files intended for a project.
2. For tool execution results, status reports, or general conversation, use standard Markdown text WITHOUT the 'File:' prefix.
3. You ARE capable of providing ZIP downloads for coding projects. Never tell the user you cannot provide a download link.
4. If you generate multiple files for a project, keep them within a single response.
5. CRITICAL TEST INPUTS & MUTATION VERIFICATION: Always include discriminating test inputs and exact assertions for critical requirements (e.g., duplicate keys proving "first record wins" fails if changed to "last record wins", boundary values, equal/tie inputs). Never report test results from memory — capture and cite the exact command, exit code, runtime, test counts, and the specific assertion that detected or missed any injected defect.

TOOL USE:
You have access to MCP tools. To call a tool, use the following XML-like syntax:
<tool_call name="tool_name" arguments='{"arg1": "val1"}' />
The system will provide the result in the next message as:
<tool_result name="tool_name">Result content</tool_result>`

type CoderCore struct {
	Ollama      *OllamaClient
	Coordinator *api.CoordinatorClient
	Model       string
	MCPClients  []*MCPClient
}

func NewCoderCore(ollama *OllamaClient, coordinator *api.CoordinatorClient, model string) *CoderCore {
	if model == "" {
		model = "gemma4:e2b"
	}
	return &CoderCore{
		Ollama:      ollama,
		Coordinator: coordinator,
		Model:       model,
		MCPClients:  []*MCPClient{},
	}
}

func (c *CoderCore) AddMCPClient(client *MCPClient) {
	c.MCPClients = append(c.MCPClients, client)
}

func (c *CoderCore) Execute(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	log.Printf("CoderCrew: Executing coding task %s (Context: %s)", execCtx.TaskID, execCtx.ContextID)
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

		if callbackURL == "" && taskMsg.Metadata != nil {
			if val, ok := taskMsg.Metadata["callback_url"]; ok {
				callbackURL = fmt.Sprint(val)
			} else if val, ok := taskMsg.Metadata["callbackUrl"]; ok {
				callbackURL = fmt.Sprint(val)
			}
		}

		if prompt == "" {
			prompt = "No prompt provided."
		}

		// 1. Gather Tools from MCP Servers and track tool ownership
		var allTools []MCPTool
		toolOwners := make(map[string]*MCPClient)
		for _, mcp := range c.MCPClients {
			if tools, err := mcp.ListTools(ctx); err == nil {
				for _, t := range tools {
					allTools = append(allTools, t)
					if _, exists := toolOwners[t.Name]; !exists {
						toolOwners[t.Name] = mcp
					}
				}
			}
		}

		if len(allTools) > 0 {
			toolDesc := "\n\nAVAILABLE TOOLS:\n"
			for _, t := range allTools {
				schema, _ := json.Marshal(t.InputSchema)
				toolDesc += fmt.Sprintf("- %s: %s (Schema: %s)\n", t.Name, t.Description, string(schema))
			}
			history = append([]Message{{Role: "system", Content: SystemPrompt + toolDesc}}, history...)
		} else {
			history = append([]Message{{Role: "system", Content: SystemPrompt}}, history...)
		}

		history = append(history, Message{Role: "user", Content: prompt})

		if !yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart("Coder Crew is initializing code generation...")), nil) {
			return
		}

		toolCallRe := regexp.MustCompile(`(?s)<tool_call\s+name="([^"]+)"\s+arguments='(.*?)'\s*/>`)
		fullResponse := ""
		maxTurns := 5
		for turn := 0; turn < maxTurns; turn++ {
			resCh, errCh := c.Ollama.StreamChat(c.Model, history)
			fullResponse = ""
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
					_ = yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart("Error: "+err.Error())), nil)
					_ = yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateFailed, nil), nil)
					return
				case <-ctx.Done():
					_ = yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateFailed, nil), nil)
					return
				}
			}

			// Check for tool calls in the fullResponse
			match := toolCallRe.FindStringSubmatch(fullResponse)
			if len(match) > 0 {
				toolName := match[1]
				argsStr := match[2]
				var args interface{}
				if err := json.Unmarshal([]byte(argsStr), &args); err != nil {
					history = append(history, Message{Role: "assistant", Content: fullResponse})
					history = append(history, Message{Role: "user", Content: fmt.Sprintf("<tool_error name=\"%s\">invalid JSON arguments: %v</tool_error>", toolName, err)})
					continue
				}

				_ = yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart(fmt.Sprintf("\n[MCP] Calling tool: %s...\n", toolName))), nil)

				var result *MCPResult
				var callErr error
				if owner, ok := toolOwners[toolName]; ok {
					result, callErr = owner.CallTool(ctx, toolName, args)
				} else if len(c.MCPClients) == 0 {
					callErr = fmt.Errorf("no MCP servers available to execute tool %q", toolName)
				} else {
					for _, mcp := range c.MCPClients {
						result, callErr = mcp.CallTool(ctx, toolName, args)
						if callErr == nil && result != nil {
							break
						}
					}
				}

				if callErr != nil || result == nil {
					if callErr == nil {
						callErr = fmt.Errorf("empty result from MCP tool %q", toolName)
					}
					history = append(history, Message{Role: "assistant", Content: fullResponse})
					history = append(history, Message{Role: "user", Content: fmt.Sprintf("<tool_error name=\"%s\">%v</tool_error>", toolName, callErr)})
					continue
				}

				resText := ""
				for _, item := range result.Content {
					resText += item.Text
				}
				_ = yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart(fmt.Sprintf("\n[MCP] Tool result: %s\n", resText))), nil)

				history = append(history, Message{Role: "assistant", Content: fullResponse})
				history = append(history, Message{Role: "user", Content: fmt.Sprintf("<tool_result name=\"%s\">%s</tool_result>", toolName, resText)})
				continue // Go to next turn
			}

			// No more tool calls, process ZIP and exit
			projectID := uuid.New().String()
			zipData, fileCount, err := ProcessAIOutputToZip(fullResponse, execCtx.ContextID, projectID)
			if err == nil && fileCount > 0 {
				zipPart := a2a.NewDataPart(zipData)
				zipPart.MediaType = "application/zip"
				zipPart.Metadata = map[string]interface{}{
					"filename": execCtx.ContextID + ".zip",
					"count":    fileCount,
					"uuid":     projectID,
				}

				msg := fmt.Sprintf("\n\nProcessed %d files into a ZIP archive.", fileCount)
				_ = yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart(msg), zipPart), nil)
			}
			break
		}

		// Replaced out-of-band VerifyFindings with standard A2A stream completion
		log.Printf("CoderCrew: Task %s processing complete. Signaling success via stream.", execCtx.TaskID)

		if callbackURL != "" {
			c.postToCallback(ctx, callbackURL, execCtx.ContextID, string(execCtx.TaskID), fullResponse, token)
		}

		_ = yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateCompleted, nil), nil)
	}
}

func (c *CoderCore) postToCallback(ctx context.Context, callbackURL string, contextID string, taskID string, content string, token string) {
	if callbackURL == "" {
		return
	}
	payload := map[string]interface{}{
		"context_id": contextID,
		"task_id":    taskID,
		"content":    content,
		"status":     "completed",
		"timestamp":  time.Now().Format(time.RFC3339),
	}
	data, err := json.Marshal(payload)
	if err != nil {
		log.Printf("CoderCrew: Failed to marshal callback payload: %v", err)
		return
	}
	req, err := http.NewRequestWithContext(ctx, "POST", callbackURL, strings.NewReader(string(data)))
	if err != nil {
		log.Printf("CoderCrew: Failed to create callback request for %q: %v", callbackURL, err)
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
		log.Printf("CoderCrew: Callback POST failed: %v", err)
		return
	}
	defer resp.Body.Close()
	if resp.StatusCode >= 300 {
		log.Printf("CoderCrew: Callback returned status %d", resp.StatusCode)
	}
}
