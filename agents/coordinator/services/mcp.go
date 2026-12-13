package services

import (
	"context"
	"fmt"
	"log"
	"os"
	"strings"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2asrv"
	"github.com/google/uuid"
	"github.com/modelcontextprotocol/go-sdk/mcp"
)

type DelegateToAgentArgs struct {
	AgentName string `json:"agent_name" jsonschema:"The name of the agent to call (Mustafa, Jacque, Andor, CoderCrew)"`
	Query     string `json:"query" jsonschema:"The specific question or request for the sub-agent"`
}

// RunMCPServer executes the Stdio JSON-RPC 2.0 loop using Go SDK
func (e *NefertitiExecutor) RunMCPServer() {
	// MCP communicates strictly over stdout/stdin.
	// Therefore, all logger output MUST go to stderr or a file immediately.
	logFile, err := os.OpenFile("coordinator_mcp.log", os.O_CREATE|os.O_WRONLY|os.O_APPEND, 0666)
	if err == nil {
		log.SetOutput(logFile)
	} else {
		log.SetOutput(os.Stderr)
	}

	log.Println("🔑 Coordinator MCP Server starting up using Go SDK...")

	// 1. Initialize Server
	server := mcp.NewServer(&mcp.Implementation{
		Name:    "NefertitiCoordinator",
		Version: "1.0.0",
	}, nil)

	// 2. Add 'delegate_to_agent' Tool
	mcp.AddTool(server, &mcp.Tool{
		Name:        "delegate_to_agent",
		Description: "Delegates a specific technical task to a specialized sub-agent (Mustafa for Research, Jacque for Security, Andor for Infrastructure, CoderCrew for Code/Files).",
	}, func(ctx context.Context, req *mcp.CallToolRequest, args DelegateToAgentArgs) (*mcp.CallToolResult, any, error) {
		log.Printf("Tool 'delegate_to_agent' invoked: agent_name='%s', query_len=%d", args.AgentName, len(args.Query))

		if args.AgentName == "" {
			return nil, nil, fmt.Errorf("agent_name argument is required")
		}
		if args.Query == "" {
			return nil, nil, fmt.Errorf("query argument is required")
		}

		// Normalize/validate agent name
		agentName := ""
		validAgent := false
		for _, name := range []string{"Mustafa", "Jacque", "Andor", "CoderCrew"} {
			if strings.EqualFold(args.AgentName, name) {
				agentName = name
				validAgent = true
				break
			}
		}

		if !validAgent {
			return nil, nil, fmt.Errorf("invalid agent name '%s'. Must be Mustafa, Jacque, Andor, or CoderCrew", args.AgentName)
		}

		// Delegate internally
		resText, err := e.callSubagentMCP(agentName, args.Query)
		if err != nil {
			log.Printf("Tool delegation failed: %v", err)
			return nil, nil, err
		}

		return &mcp.CallToolResult{
			Content: []mcp.Content{
				&mcp.TextContent{
					Text: resText,
				},
			},
		}, nil, nil
	})

	log.Println("Starting Go SDK MCP Server stdio transport loop...")
	if err := server.Run(context.Background(), &mcp.StdioTransport{}); err != nil {
		log.Fatalf("MCP Server terminated with critical error: %v", err)
	}
}

func (e *NefertitiExecutor) callSubagentMCP(agentName, query string) (string, error) {
	ctx := context.Background()

	execCtx := &a2asrv.ExecutorContext{
		TaskID:    a2a.TaskID("mcp-" + uuid.NewString()),
		ContextID: "mcp-session",
		Message: &a2a.Message{
			ID:        a2a.NewMessageID(),
			Role:      a2a.MessageRoleUser,
			ContextID: "mcp-session",
			Parts: []*a2a.Part{
				a2a.NewTextPart(query),
			},
		},
	}

	var accumulatedText strings.Builder
	yield := func(evt a2a.Event, err error) bool {
		if err != nil {
			return false
		}
		switch v := evt.(type) {
		case *a2a.TaskArtifactUpdateEvent:
			for _, p := range v.Artifact.Parts {
				accumulatedText.WriteString(p.Text())
			}
		case *a2a.TaskStatusUpdateEvent:
			if v.Status.Message != nil {
				for _, p := range v.Status.Message.Parts {
					accumulatedText.WriteString(p.Text())
				}
			}
		}
		return true
	}

	resultText, err := e.delegateToSubagent(ctx, execCtx, agentName, yield)
	if err != nil {
		return "", err
	}

	if resultText == "" {
		resultText = accumulatedText.String()
	}

	if resultText == "" {
		resultText = fmt.Sprintf("Subagent %s completed the task but returned no textual output.", agentName)
	}
	return resultText, nil
}
