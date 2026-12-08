package services

import (
	"archive/zip"
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2asrv"
)

func TestProcessAIOutputToZip_SanitizesPaths(t *testing.T) {
	t.Setenv("CODER_OUTPUT_DIR", t.TempDir())

	aiOut := strings.Join([]string{
		"File: src/app.py",
		"```python",
		"print('hello')",
		"```",
		"",
		"File: ../../etc/evil.txt",
		"```txt",
		"traversal",
		"```",
		"",
		"File: /etc/abs.go",
		"```golang",
		"package main",
		"```",
	}, "\n")

	zipBytes, count, err := ProcessAIOutputToZip(aiOut, "ctx-1", "proj-1")
	if err != nil {
		t.Fatalf("ProcessAIOutputToZip failed: %v", err)
	}
	if count != 3 {
		t.Fatalf("expected 3 files, got %d", count)
	}

	zr, err := zip.NewReader(bytes.NewReader(zipBytes), int64(len(zipBytes)))
	if err != nil {
		t.Fatalf("invalid zip produced: %v", err)
	}

	names := make([]string, 0, len(zr.File))
	for _, f := range zr.File {
		names = append(names, f.Name)
		if strings.HasPrefix(f.Name, "/") || strings.Contains(f.Name, "..") {
			t.Fatalf("unsafe zip entry name: %q", f.Name)
		}
	}
	if names[0] != "src/app.py" {
		t.Errorf("expected first file src/app.py, got %q", names[0])
	}
	if names[1] != "generated_file_2.txt" {
		t.Errorf("expected sanitized fallback generated_file_2.txt, got %q", names[1])
	}
	if names[2] != "generated_file_3.go" {
		t.Errorf("expected sanitized fallback generated_file_3.go, got %q", names[2])
	}
}

func TestCoderCoreExecute_EmitsCompletedAndHandlesInvalidCallback(t *testing.T) {
	t.Setenv("CODER_OUTPUT_DIR", t.TempDir())

	llmSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/x-ndjson")
		resp := ChatResponse{
			Model:   "test-model",
			Message: Message{Role: "assistant", Content: "File: hello.py\n```python\nprint('hi')\n```"},
			Done:    true,
		}
		_ = json.NewEncoder(w).Encode(resp)
	}))
	defer llmSrv.Close()

	client := NewOllamaClient("", llmSrv.URL)
	client.SetFallback(llmSrv.URL, "test-model")
	core := NewCoderCore(client, nil, "test-model")

	execCtx := &a2asrv.ExecutorContext{
		TaskID:    "task-ok-1",
		ContextID: "ctx-ok-1",
		Message: &a2a.Message{
			ID:   "msg-1",
			Role: a2a.MessageRoleUser,
			Parts: []*a2a.Part{
				a2a.NewTextPart("Write hello.py"),
			},
			Metadata: map[string]any{
				"callback_url": "://bad-callback-url",
			},
		},
	}

	var sawWorking, sawCompleted, sawZip bool
	for ev, err := range core.Execute(context.Background(), execCtx) {
		if err != nil {
			t.Fatalf("unexpected stream error: %v", err)
		}
		switch e := ev.(type) {
		case *a2a.TaskStatusUpdateEvent:
			if e.Status.State == a2a.TaskStateWorking {
				sawWorking = true
			}
			if e.Status.State == a2a.TaskStateCompleted {
				sawCompleted = true
			}
		case *a2a.TaskArtifactUpdateEvent:
			if e.Artifact != nil {
				for _, p := range e.Artifact.Parts {
					if p.MediaType == "application/zip" {
						sawZip = true
					}
				}
			}
		}
	}

	if !sawWorking {
		t.Errorf("expected TaskStateWorking event")
	}
	if !sawZip {
		t.Errorf("expected application/zip artifact event")
	}
	if !sawCompleted {
		t.Errorf("expected TaskStateCompleted terminal event")
	}
}

func TestCoderCoreExecute_EmitsFailedOnLLMError(t *testing.T) {
	failSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Error(w, "upstream failure", http.StatusInternalServerError)
	}))
	defer failSrv.Close()

	client := NewOllamaClient("", failSrv.URL)
	client.SetFallback(failSrv.URL, "test-model")
	core := NewCoderCore(client, nil, "test-model")

	execCtx := &a2asrv.ExecutorContext{
		TaskID:    "task-err-1",
		ContextID: "ctx-err-1",
		Message: &a2a.Message{
			ID:    "msg-2",
			Role:  a2a.MessageRoleUser,
			Parts: []*a2a.Part{a2a.NewTextPart("Trigger error")},
		},
	}

	var sawFailed bool
	for ev := range core.Execute(context.Background(), execCtx) {
		if st, ok := ev.(*a2a.TaskStatusUpdateEvent); ok && st.Status.State == a2a.TaskStateFailed {
			sawFailed = true
		}
	}
	if !sawFailed {
		t.Fatalf("expected TaskStateFailed event on LLM stream error")
	}
}

func TestCoderCoreExecute_ToolCallWithoutMCPClientsDoesNotPanic(t *testing.T) {
	t.Setenv("CODER_OUTPUT_DIR", t.TempDir())

	var calls atomic.Int32
	llmSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		n := calls.Add(1)
		w.Header().Set("Content-Type", "application/x-ndjson")
		content := `<tool_call name="echo" arguments='{"text": "it'\''s ok"}' />`
		if n > 1 {
			content = "Completed without MCP tool."
		}
		_ = json.NewEncoder(w).Encode(ChatResponse{
			Model:   "test-model",
			Message: Message{Role: "assistant", Content: content},
			Done:    true,
		})
	}))
	defer llmSrv.Close()

	client := NewOllamaClient("", llmSrv.URL)
	client.SetFallback(llmSrv.URL, "test-model")
	core := NewCoderCore(client, nil, "test-model")

	execCtx := &a2asrv.ExecutorContext{
		TaskID:    "task-tool-1",
		ContextID: "ctx-tool-1",
		Message: &a2a.Message{
			ID:    "msg-3",
			Role:  a2a.MessageRoleUser,
			Parts: []*a2a.Part{a2a.NewTextPart("Call a tool")},
		},
	}

	var sawCompleted bool
	for ev := range core.Execute(context.Background(), execCtx) {
		if st, ok := ev.(*a2a.TaskStatusUpdateEvent); ok && st.Status.State == a2a.TaskStateCompleted {
			sawCompleted = true
		}
	}
	if !sawCompleted {
		t.Fatalf("expected TaskStateCompleted after graceful tool error recovery")
	}
	if calls.Load() < 2 {
		t.Fatalf("expected LLM to receive tool_error follow-up turn, calls=%d", calls.Load())
	}
}

func TestOllamaClient_UsesConfiguredFallbackModel(t *testing.T) {
	primarySrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Error(w, "cloud down", http.StatusBadGateway)
	}))
	defer primarySrv.Close()

	var receivedModel string
	fallbackSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var req ChatRequest
		_ = json.NewDecoder(r.Body).Decode(&req)
		receivedModel = req.Model
		_ = json.NewEncoder(w).Encode(ChatResponse{
			Model:   req.Model,
			Message: Message{Role: "assistant", Content: "fallback-ok"},
			Done:    true,
		})
	}))
	defer fallbackSrv.Close()

	client := NewOllamaClient("key", primarySrv.URL)
	client.SetFallback(fallbackSrv.URL, "custom-fallback:7b")

	resCh, errCh := client.StreamChat("primary-model", []Message{{Role: "user", Content: "hi"}})
	var out strings.Builder
	for chunk := range resCh {
		out.WriteString(chunk)
	}
	for err := range errCh {
		if err != nil {
			t.Fatalf("unexpected fallback error: %v", err)
		}
	}

	if receivedModel != "custom-fallback:7b" {
		t.Fatalf("expected fallback model custom-fallback:7b, got %q", receivedModel)
	}
	if out.String() != "fallback-ok" {
		t.Fatalf("expected fallback-ok output, got %q", out.String())
	}
}

func TestMCPClient_LargePayloadAndInitializeNotification(t *testing.T) {
	c2sR, c2sW := io.Pipe()
	s2cR, s2cW := io.Pipe()

	client := &MCPClient{
		stdin:   c2sW,
		stdout:  s2cR,
		pending: make(map[int64]chan *JSONRPCResponse),
		nextID:  1,
	}
	go client.readLoop()

	sawInitializedNotif := make(chan bool, 1)
	largeText := strings.Repeat("A", 128*1024) // > 64KB default bufio.Scanner limit

	go func() {
		defer s2cW.Close()
		dec := json.NewDecoder(c2sR)
		for {
			var req JSONRPCRequest
			if err := dec.Decode(&req); err != nil {
				return
			}
			switch req.Method {
			case "initialize":
				resp := JSONRPCResponse{
					JSONRPC: "2.0",
					ID:      req.ID,
					Result:  json.RawMessage(`{"protocolVersion":"2024-11-05"}`),
				}
				b, _ := json.Marshal(resp)
				_, _ = s2cW.Write(append(b, '\n'))
			case "notifications/initialized":
				sawInitializedNotif <- true
			case "tools/call":
				resBytes, _ := json.Marshal(map[string]any{
					"content": []map[string]string{{"type": "text", "text": largeText}},
				})
				resp := JSONRPCResponse{
					JSONRPC: "2.0",
					ID:      req.ID,
					Result:  resBytes,
				}
				b, _ := json.Marshal(resp)
				_, _ = s2cW.Write(append(b, '\n'))
			}
		}
	}()

	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()

	if err := client.Initialize(ctx); err != nil {
		t.Fatalf("Initialize failed: %v", err)
	}
	select {
	case <-sawInitializedNotif:
	case <-time.After(2 * time.Second):
		t.Fatalf("expected notifications/initialized notification")
	}

	res, err := client.CallTool(ctx, "big_tool", map[string]any{})
	if err != nil {
		t.Fatalf("CallTool failed on >64KB response: %v", err)
	}
	if len(res.Content) != 1 || len(res.Content[0].Text) != len(largeText) {
		t.Fatalf("expected %d bytes, got %d", len(largeText), len(res.Content[0].Text))
	}
	_ = c2sW.Close()
}
