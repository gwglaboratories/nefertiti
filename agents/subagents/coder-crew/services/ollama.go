package services

import (
	"bufio"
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
	FallbackURL   string
	FallbackModel string
}

type Message struct {
	Role    string `json:"role"`
	Content string `json:"content"`
}

type ChatRequest struct {
	Model    string    `json:"model"`
	Messages []Message `json:"messages"`
	Stream   bool      `json:"stream"`
}

type ChatResponse struct {
	Model     string    `json:"model"`
	CreatedAt time.Time `json:"created_at"`
	Message   Message   `json:"message"`
	Done      bool      `json:"done"`
}

type OpenRouterResponse struct {
	Choices []struct {
		Delta struct {
			Content string `json:"content"`
		} `json:"delta"`
		FinishReason string `json:"finish_reason"`
	} `json:"choices"`
}

func NewOllamaClient(apiKey, apiUrl string) *OllamaClient {
	return &OllamaClient{
		APIKey:        apiKey,
		APIUrl:        apiUrl,
		FallbackURL:   "http://localhost:11434",
		FallbackModel: "gemma4:e2b",
	}
}

func (c *OllamaClient) SetFallback(fallbackURL, fallbackModel string) {
	if strings.TrimSpace(fallbackURL) != "" {
		c.FallbackURL = strings.TrimSpace(fallbackURL)
	}
	if strings.TrimSpace(fallbackModel) != "" {
		c.FallbackModel = strings.TrimSpace(fallbackModel)
	}
}

func (c *OllamaClient) executeOllamaStream(targetUrl, apiKey, model string, messages []Message, resCh chan<- string) error {
	reqBody := ChatRequest{
		Model:    model,
		Messages: messages,
		Stream:   true,
	}
	data, err := json.Marshal(reqBody)
	if err != nil {
		return err
	}

	endpoint := strings.TrimRight(targetUrl, "/") + "/api/chat"
	req, err := http.NewRequest("POST", endpoint, bytes.NewBuffer(data))
	if err != nil {
		return err
	}

	req.Header.Set("Content-Type", "application/json")
	if apiKey != "" {
		req.Header.Set("Authorization", "Bearer "+apiKey)
	}

	client := &http.Client{Timeout: 180 * time.Second}
	resp, err := client.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		body, _ := io.ReadAll(resp.Body)
		return fmt.Errorf("ollama status %d: %s", resp.StatusCode, string(body))
	}

	decoder := json.NewDecoder(resp.Body)
	for {
		var chatResp ChatResponse
		if err := decoder.Decode(&chatResp); err != nil {
			if err == io.EOF {
				break
			}
			return err
		}
		resCh <- chatResp.Message.Content
		if chatResp.Done {
			break
		}
	}
	return nil
}

func (c *OllamaClient) executeOpenRouterStream(targetUrl, apiKey, model string, messages []Message, resCh chan<- string) error {
	reqBody := struct {
		Model    string    `json:"model"`
		Messages []Message `json:"messages"`
		Stream   bool      `json:"stream"`
		Provider struct {
			ZDR bool `json:"zdr"`
		} `json:"provider"`
	}{
		Model:    model,
		Messages: messages,
		Stream:   true,
		Provider: struct {
			ZDR bool `json:"zdr"`
		}{
			ZDR: true,
		},
	}
	data, err := json.Marshal(reqBody)
	if err != nil {
		return err
	}

	endpoint := strings.TrimRight(targetUrl, "/")
	if !strings.HasSuffix(endpoint, "/chat/completions") {
		endpoint += "/chat/completions"
	}

	req, err := http.NewRequest("POST", endpoint, bytes.NewBuffer(data))
	if err != nil {
		return err
	}

	req.Header.Set("Content-Type", "application/json")
	if apiKey != "" {
		req.Header.Set("Authorization", "Bearer "+apiKey)
	}

	client := &http.Client{Timeout: 180 * time.Second}
	resp, err := client.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		body, _ := io.ReadAll(resp.Body)
		return fmt.Errorf("openrouter status %d: %s", resp.StatusCode, string(body))
	}

	scanner := bufio.NewScanner(resp.Body)
	for scanner.Scan() {
		line := scanner.Text()
		if strings.HasPrefix(line, "data: ") {
			dataStr := strings.TrimPrefix(line, "data: ")
			if dataStr == "[DONE]" {
				break
			}
			var orResp OpenRouterResponse
			if err := json.Unmarshal([]byte(dataStr), &orResp); err == nil {
				if len(orResp.Choices) > 0 {
					resCh <- orResp.Choices[0].Delta.Content
				}
			}
		}
	}
	return scanner.Err()
}

func (c *OllamaClient) StreamChat(model string, messages []Message) (<-chan string, <-chan error) {
	resCh := make(chan string)
	errCh := make(chan error, 1)

	go func() {
		defer close(resCh)
		defer close(errCh)

		fallbackModel := c.FallbackModel
		if fallbackModel == "" {
			fallbackModel = "gemma4:e2b"
		}

		if strings.Contains(c.APIUrl, "openrouter.ai") {
			log.Printf("Subagent calling OpenRouter: %s", c.APIUrl)
			err := c.executeOpenRouterStream(c.APIUrl, c.APIKey, model, messages, resCh)
			if err != nil {
				log.Printf("OpenRouter call failed or out of credits (%v). Falling back to local Ollama (%s, model=%s)...", err, c.FallbackURL, fallbackModel)
				errLocal := c.executeOllamaStream(c.FallbackURL, "", fallbackModel, messages, resCh)
				if errLocal != nil {
					errCh <- fmt.Errorf("openrouter error: %v; local fallback error: %v", err, errLocal)
				}
			}
			return
		}

		// Primary call to Ollama (api.ollama.com for testing, or local)
		err := c.executeOllamaStream(c.APIUrl, c.APIKey, model, messages, resCh)
		if err != nil && c.APIUrl != c.FallbackURL {
			log.Printf("Cloud Ollama API call failed (%v). Falling back to local Ollama (%s, model=%s)...", err, c.FallbackURL, fallbackModel)
			errLocal := c.executeOllamaStream(c.FallbackURL, "", fallbackModel, messages, resCh)
			if errLocal != nil {
				errCh <- fmt.Errorf("cloud ollama error: %v; local fallback error: %v", err, errLocal)
			}
		} else if err != nil {
			errCh <- err
		}
	}()

	return resCh, errCh
}
