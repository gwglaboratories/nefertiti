package services

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net/http"
	"strings"
	"time"
)

type OllamaClient struct {
	APIKey        string
	APIUrl        string
	Model         string
	IsOpenRouter  bool
	FallbackURL   string
	FallbackModel string
}

type Message struct {
	Role      string     `json:"role"`
	Content   string     `json:"content"`
	ToolCalls []ToolCall `json:"tool_calls,omitempty"`
}

type ToolCall struct {
	Function FunctionCall `json:"function"`
}

type FunctionCall struct {
	Name      string          `json:"name"`
	Arguments json.RawMessage `json:"arguments"`
}

type Tool struct {
	Type     string   `json:"type"`
	Function Function `json:"function"`
}

type Function struct {
	Name        string     `json:"name"`
	Description string     `json:"description"`
	Parameters  Parameters `json:"parameters"`
}

type Parameters struct {
	Type       string              `json:"type"`
	Properties map[string]Property `json:"properties"`
	Required   []string            `json:"required"`
}

type Property struct {
	Type        string   `json:"type"`
	Description string   `json:"description,omitempty"`
	Enum        []string `json:"enum,omitempty"`
}

type ChatRequest struct {
	Model    string                 `json:"model"`
	Messages []Message              `json:"messages"`
	Tools    []Tool                 `json:"tools,omitempty"`
	Stream   bool                   `json:"stream"`
	Options  map[string]interface{} `json:"options,omitempty"`
}

type ChatResponse struct {
	Message Message `json:"message"`
	Done    bool    `json:"done"`
}

type OpenRouterProvider struct {
	ZDR bool `json:"zdr"`
}

type OpenRouterChatRequest struct {
	Model    string             `json:"model"`
	Messages []Message          `json:"messages"`
	Tools    []Tool             `json:"tools,omitempty"`
	Stream   bool               `json:"stream"`
	Provider OpenRouterProvider `json:"provider"`
}

type openRouterToolCall struct {
	ID       string `json:"id,omitempty"`
	Type     string `json:"type,omitempty"`
	Function struct {
		Name      string          `json:"name"`
		Arguments json.RawMessage `json:"arguments"`
	} `json:"function"`
}

type openRouterMessage struct {
	Role      string               `json:"role"`
	Content   string               `json:"content"`
	ToolCalls []openRouterToolCall `json:"tool_calls,omitempty"`
}

type OpenRouterChatResponse struct {
	Choices []struct {
		Message openRouterMessage `json:"message"`
	} `json:"choices"`
}

func NewOllamaClient(apiKey, apiUrl, model string) *OllamaClient {
	return &OllamaClient{
		APIKey:       apiKey,
		APIUrl:       apiUrl,
		Model:        model,
		IsOpenRouter: strings.Contains(strings.ToLower(apiUrl), "openrouter.ai"),
	}
}

func (c *OllamaClient) useOpenRouter() bool {
	return c.IsOpenRouter || strings.Contains(strings.ToLower(c.APIUrl), "openrouter.ai")
}

func normalizeToolArguments(raw json.RawMessage) json.RawMessage {
	trimmed := bytes.TrimSpace(raw)
	if len(trimmed) == 0 {
		return raw
	}
	// OpenRouter/OpenAI returns function.arguments as a JSON-encoded string (e.g. "{\"agent_name\":\"Mustafa\"}").
	// Unwrap into raw JSON bytes so callers unmarshaling directly into structs work consistently with Ollama.
	if trimmed[0] == '"' {
		var argStr string
		if err := json.Unmarshal(trimmed, &argStr); err == nil {
			unwrapped := bytes.TrimSpace([]byte(argStr))
			if json.Valid(unwrapped) {
				return json.RawMessage(unwrapped)
			}
		}
	}
	return raw
}

func (c *OllamaClient) chatOpenRouter(targetUrl, apiKey, model string, messages []Message, tools []Tool) (*Message, error) {
	reqBody := OpenRouterChatRequest{
		Model:    model,
		Messages: messages,
		Tools:    tools,
		Stream:   false,
		Provider: OpenRouterProvider{
			ZDR: true,
		},
	}

	data, err := json.Marshal(reqBody)
	if err != nil {
		return nil, err
	}

	endpoint := strings.TrimRight(targetUrl, "/")
	if !strings.HasSuffix(endpoint, "/chat/completions") {
		endpoint += "/chat/completions"
	}

	req, err := http.NewRequest("POST", endpoint, bytes.NewBuffer(data))
	if err != nil {
		return nil, err
	}

	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("HTTP-Referer", "http://localhost:3333")
	req.Header.Set("X-Title", "Nefertiti")
	if apiKey != "" {
		req.Header.Set("Authorization", "Bearer "+apiKey)
	}

	client := &http.Client{Timeout: 120 * time.Second}
	resp, err := client.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		body, _ := io.ReadAll(resp.Body)
		return nil, fmt.Errorf("openrouter api error: status %d, body %s", resp.StatusCode, string(body))
	}

	var orResp OpenRouterChatResponse
	if err := json.NewDecoder(resp.Body).Decode(&orResp); err != nil {
		return nil, err
	}
	if len(orResp.Choices) == 0 {
		return nil, fmt.Errorf("openrouter api error: empty choices")
	}

	choiceMsg := orResp.Choices[0].Message
	msg := &Message{
		Role:    choiceMsg.Role,
		Content: choiceMsg.Content,
	}
	if len(choiceMsg.ToolCalls) > 0 {
		msg.ToolCalls = make([]ToolCall, 0, len(choiceMsg.ToolCalls))
		for _, tc := range choiceMsg.ToolCalls {
			msg.ToolCalls = append(msg.ToolCalls, ToolCall{
				Function: FunctionCall{
					Name:      tc.Function.Name,
					Arguments: normalizeToolArguments(tc.Function.Arguments),
				},
			})
		}
	}

	return msg, nil
}

func (c *OllamaClient) chatOllama(targetUrl, apiKey, model string, messages []Message, tools []Tool, options map[string]interface{}) (*Message, error) {
	reqBody := ChatRequest{
		Model:    model,
		Messages: messages,
		Tools:    tools,
		Stream:   false,
		Options:  options,
	}

	data, err := json.Marshal(reqBody)
	if err != nil {
		return nil, err
	}

	endpoint := strings.TrimRight(targetUrl, "/") + "/api/chat"
	req, err := http.NewRequest("POST", endpoint, bytes.NewBuffer(data))
	if err != nil {
		return nil, err
	}

	req.Header.Set("Content-Type", "application/json")
	if apiKey != "" {
		req.Header.Set("Authorization", "Bearer "+apiKey)
	}

	client := &http.Client{Timeout: 120 * time.Second}
	resp, err := client.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		body, _ := io.ReadAll(resp.Body)
		return nil, fmt.Errorf("ollama api error: status %d, body %s", resp.StatusCode, string(body))
	}

	var chatResp ChatResponse
	if err := json.NewDecoder(resp.Body).Decode(&chatResp); err != nil {
		return nil, err
	}

	return &chatResp.Message, nil
}

func (c *OllamaClient) Chat(messages []Message, tools []Tool, options map[string]interface{}) (*Message, error) {
	if c.useOpenRouter() {
		msg, err := c.chatOpenRouter(c.APIUrl, c.APIKey, c.Model, messages, tools)
		if err == nil {
			return msg, nil
		}
		if c.FallbackURL != "" {
			fallbackModel := c.FallbackModel
			if fallbackModel == "" {
				fallbackModel = "gemma4:e2b"
			}
			log.Printf("Nefertiti: OpenRouter call failed (%v). Falling back to local Ollama (%s)...", err, c.FallbackURL)
			fallbackMsg, errLocal := c.chatOllama(c.FallbackURL, "", fallbackModel, messages, tools, options)
			if errLocal != nil {
				return nil, fmt.Errorf("openrouter error: %v; local fallback error: %v", err, errLocal)
			}
			return fallbackMsg, nil
		}
		return nil, err
	}

	return c.chatOllama(c.APIUrl, c.APIKey, c.Model, messages, tools, options)
}
