package services

import (
	"context"
	"encoding/json"
	"fmt"
	"iter"
	"log"
	"strings"
	"time"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2asrv"

	"agents/redundancy"
)

type HiveMonitorCore struct {
	Engine       *redundancy.HiveMonitor
	QueenWatcher *QueenIntegrityWatcher
}

func NewHiveMonitorCore(engine *redundancy.HiveMonitor) *HiveMonitorCore {
	if engine == nil {
		engine = redundancy.NewHiveMonitor(func(inc redundancy.Incident) {
			log.Printf("HiveMonitor Incident: [%s] %s (Target: %s)", inc.Severity, inc.Description, inc.Target)
		})
	}
	return &HiveMonitorCore{
		Engine: engine,
	}
}

func (c *HiveMonitorCore) SetQueenWatcher(w *QueenIntegrityWatcher) {
	c.QueenWatcher = w
}

func (c *HiveMonitorCore) Execute(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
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

		var prompt string
		for _, p := range taskMsg.Parts {
			s := fmt.Sprint(p.Content)
			if !strings.HasPrefix(s, "Bearer ") && prompt == "" {
				prompt = s
			}
		}

		if prompt == "" {
			prompt = "Audit hive processes"
		}

		log.Printf("HiveMonitorCore: Processing request: %s", prompt)

		if strings.Contains(strings.ToLower(prompt), "simulate_failure") || strings.Contains(strings.ToLower(prompt), "fail") {
			c.Engine.SimulateIssue("Intentional simulation via A2A command")
			_ = yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart("HiveMonitor: Simulated failure initiated. State is now failed.")), nil)
			_ = yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateFailed, nil), nil)
			return
		}

		if strings.Contains(strings.ToLower(prompt), "recover") {
			_ = c.Engine.Recover(redundancy.RoleSecurityMonitor)
			_ = yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart("HiveMonitor: Recovery successful. Audit loop active.")), nil)
			_ = yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateCompleted, nil), nil)
			return
		}

		// Perform process audit
		results, err := c.Engine.AuditProcesses()
		if err != nil {
			log.Printf("HiveMonitorCore: Audit error: %v", err)
			_ = yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart(fmt.Sprintf("HiveMonitor Audit Error: %v", err))), nil)
			_ = yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateFailed, nil), nil)
			return
		}

		status, errReason := c.Engine.GetStatus()
		summary := map[string]interface{}{
			"monitor":       "Hive Integrity Monitor",
			"status":        status,
			"error_reason":  errReason,
			"audited_count": len(results),
			"audit_results": results,
			"timestamp":     time.Now().Format(time.RFC3339),
		}
		if c.QueenWatcher != nil {
			summary["queen_integrity"] = c.QueenWatcher.Snapshot()
		}

		summaryJSON, _ := json.MarshalIndent(summary, "", "  ")
		if !yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart(string(summaryJSON))), nil) {
			return
		}

		yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateCompleted, nil), nil)
	}
}
