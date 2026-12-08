package services

import (
	"bufio"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"os"
	"os/exec"
	"sync"
	"time"
)

// JSONRPCRequest represents a standard JSON-RPC 2.0 request
type JSONRPCRequest struct {
	JSONRPC string      `json:"jsonrpc"`
	Method  string      `json:"method"`
	Params  interface{} `json:"params,omitempty"`
	ID      interface{} `json:"id,omitempty"`
}

// JSONRPCResponse represents a standard JSON-RPC 2.0 response
type JSONRPCResponse struct {
	JSONRPC string          `json:"jsonrpc"`
	Result  json.RawMessage `json:"result,omitempty"`
	Error   *JSONRPCError   `json:"error,omitempty"`
	ID      interface{}     `json:"id,omitempty"`
}

// JSONRPCError represents a standard JSON-RPC 2.0 error
type JSONRPCError struct {
	Code    int         `json:"code"`
	Message string      `json:"message"`
	Data    interface{} `json:"data,omitempty"`
}

// MCPTool represents an MCP tool definition
type MCPTool struct {
	Name        string      `json:"name"`
	Description string      `json:"description"`
	InputSchema interface{} `json:"inputSchema"`
}

// MCPResult represents the result of a tool call
type MCPResult struct {
	Content []struct {
		Type string `json:"type"`
		Text string `json:"text"`
	} `json:"content"`
	IsError bool `json:"isError,omitempty"`
}

// MCPClient handles communication with an MCP server
type MCPClient struct {
	lock        sync.Mutex
	writeLock   sync.Mutex
	cmd         *exec.Cmd
	stdin       io.WriteCloser
	stdout      io.ReadCloser
	pending     map[int64]chan *JSONRPCResponse
	nextID      int64
	initialized bool
}

// NewMCPClient creates a new MCP client using stdio transport
func NewMCPClient(command string, args ...string) *MCPClient {
	return &MCPClient{
		pending: make(map[int64]chan *JSONRPCResponse),
		nextID:  1,
	}
}

// Start launches the MCP server process
func (c *MCPClient) Start(command string, args ...string) error {
	c.cmd = exec.Command(command, args...)
	c.cmd.Stderr = os.Stderr

	var err error
	c.stdin, err = c.cmd.StdinPipe()
	if err != nil {
		return err
	}

	c.stdout, err = c.cmd.StdoutPipe()
	if err != nil {
		return err
	}

	if err := c.cmd.Start(); err != nil {
		return err
	}

	go c.readLoop()
	return nil
}

// readLoop listens for responses from the MCP server
func (c *MCPClient) readLoop() {
	defer func() {
		c.lock.Lock()
		for id, ch := range c.pending {
			close(ch)
			delete(c.pending, id)
		}
		c.lock.Unlock()
	}()

	scanner := bufio.NewScanner(c.stdout)
	scanner.Buffer(make([]byte, 64*1024), 4*1024*1024)
	for scanner.Scan() {
		var resp JSONRPCResponse
		if err := json.Unmarshal(scanner.Bytes(), &resp); err != nil {
			log.Printf("MCPClient: Failed to unmarshal response: %v", err)
			continue
		}

		c.lock.Lock()
		if id, ok := resp.ID.(float64); ok {
			intID := int64(id)
			if ch, ok := c.pending[intID]; ok {
				ch <- &resp
				delete(c.pending, intID)
			}
		}
		c.lock.Unlock()
	}
	if err := scanner.Err(); err != nil {
		log.Printf("MCPClient: readLoop scanner error: %v", err)
	}
}

func (c *MCPClient) writeLine(payload []byte) error {
	c.writeLock.Lock()
	defer c.writeLock.Unlock()
	if c.stdin == nil {
		return fmt.Errorf("MCP stdin is not open")
	}
	_, err := c.stdin.Write(append(payload, '\n'))
	return err
}

func (c *MCPClient) notify(method string, params interface{}) error {
	req := JSONRPCRequest{
		JSONRPC: "2.0",
		Method:  method,
		Params:  params,
	}
	data, err := json.Marshal(req)
	if err != nil {
		return err
	}
	return c.writeLine(data)
}

// call sends a JSON-RPC request and waits for a response
func (c *MCPClient) call(ctx context.Context, method string, params interface{}) (*JSONRPCResponse, error) {
	c.lock.Lock()
	id := c.nextID
	c.nextID++
	ch := make(chan *JSONRPCResponse, 1)
	c.pending[id] = ch
	c.lock.Unlock()

	cleanupPending := func() {
		c.lock.Lock()
		delete(c.pending, id)
		c.lock.Unlock()
	}

	req := JSONRPCRequest{
		JSONRPC: "2.0",
		Method:  method,
		Params:  params,
		ID:      id,
	}

	data, err := json.Marshal(req)
	if err != nil {
		cleanupPending()
		return nil, err
	}

	if err := c.writeLine(data); err != nil {
		cleanupPending()
		return nil, err
	}

	timer := time.NewTimer(30 * time.Second)
	defer timer.Stop()

	select {
	case resp, ok := <-ch:
		if !ok || resp == nil {
			return nil, fmt.Errorf("MCP connection closed while waiting for %s", method)
		}
		if resp.Error != nil {
			return nil, fmt.Errorf("MCP Error (%d): %s", resp.Error.Code, resp.Error.Message)
		}
		return resp, nil
	case <-ctx.Done():
		cleanupPending()
		return nil, ctx.Err()
	case <-timer.C:
		cleanupPending()
		return nil, fmt.Errorf("MCP request timed out")
	}
}

// Initialize performs the MCP handshake
func (c *MCPClient) Initialize(ctx context.Context) error {
	params := map[string]interface{}{
		"protocolVersion": "2024-11-05",
		"capabilities":    map[string]interface{}{},
		"clientInfo": map[string]string{
			"name":    "Nefertiti-Coder-Crew",
			"version": "1.0.0",
		},
	}

	_, err := c.call(ctx, "initialize", params)
	if err != nil {
		return err
	}

	if err := c.notify("notifications/initialized", nil); err != nil {
		log.Printf("MCPClient: Warning: failed to send notifications/initialized: %v", err)
	}

	c.initialized = true
	return nil
}

// ListTools retrieves available tools from the MCP server
func (c *MCPClient) ListTools(ctx context.Context) ([]MCPTool, error) {
	resp, err := c.call(ctx, "tools/list", nil)
	if err != nil {
		return nil, err
	}

	var result struct {
		Tools []MCPTool `json:"tools"`
	}
	if err := json.Unmarshal(resp.Result, &result); err != nil {
		return nil, err
	}

	return result.Tools, nil
}

// CallTool executes a tool on the MCP server
func (c *MCPClient) CallTool(ctx context.Context, name string, arguments interface{}) (*MCPResult, error) {
	params := map[string]interface{}{
		"name":      name,
		"arguments": arguments,
	}

	resp, err := c.call(ctx, "tools/call", params)
	if err != nil {
		return nil, err
	}

	var result MCPResult
	if err := json.Unmarshal(resp.Result, &result); err != nil {
		return nil, err
	}

	return &result, nil
}

// Close shuts down the MCP server process
func (c *MCPClient) Close() {
	if c.stdin != nil {
		c.stdin.Close()
	}
	if c.cmd != nil && c.cmd.Process != nil {
		c.cmd.Process.Kill()
	}
}
