package redundancy

import (
	"context"
	"fmt"
	"strings"
	"sync"
	"time"
)

// HiveMonitor implements the "Hive Integrity Monitor: Continuous Real-Time System Audit"
// node in core.png. It tracks active agent tasks, continuously audits their vitality and
// errors, triggers immediate hive pause on malfunction, and supports Queen takeover/recovery.
type HiveMonitor struct {
	mu            sync.RWMutex
	name          string
	status        HealthStatus
	failureReason string
	processes     map[string]*MonitoredProcess
	pauseState    HivePauseState
	lastHeartbeat time.Time
	auditCount    int
	stallTimeout  time.Duration
	onIncident    func(Incident)
	ctx           context.Context
	cancel        context.CancelFunc
	auditRunning  bool
}

// NewHiveMonitor creates a new HiveMonitor instance.
func NewHiveMonitor(onIncident func(Incident)) *HiveMonitor {
	ctx, cancel := context.WithCancel(context.Background())
	return &HiveMonitor{
		name:          "Hive Integrity Monitor",
		status:        StatusHealthy,
		processes:     make(map[string]*MonitoredProcess),
		lastHeartbeat: time.Now(),
		stallTimeout:  60 * time.Second,
		onIncident:    onIncident,
		ctx:           ctx,
		cancel:        cancel,
	}
}

// SetStallTimeout overrides the heartbeat timeout used to detect stalled processes.
func (h *HiveMonitor) SetStallTimeout(d time.Duration) {
	h.mu.Lock()
	defer h.mu.Unlock()
	if d > 0 {
		h.stallTimeout = d
	}
}

// RegisterProcess starts tracking an agent task or background execution.
func (h *HiveMonitor) RegisterProcess(id, name, agent string) {
	h.RegisterProcessWithOptions(id, name, agent, TriggerTier3Request, 0, 0)
}

// RegisterProcessWithSource tracks an agent task along with its Trigger Source (Tier 3 vs Security).
func (h *HiveMonitor) RegisterProcessWithSource(id, name, agent string, source TriggerSource) {
	h.RegisterProcessWithOptions(id, name, agent, source, 0, 0)
}

// RegisterProcessWithOptions tracks an agent task with optional per-process stall and wall-clock timeouts.
func (h *HiveMonitor) RegisterProcessWithOptions(id, name, agent string, source TriggerSource, stallTimeout, maxDuration time.Duration) {
	h.mu.Lock()
	defer h.mu.Unlock()

	if source == "" {
		source = TriggerTier3Request
	}
	now := time.Now()
	h.processes[id] = &MonitoredProcess{
		ID:              id,
		Name:            name,
		TargetAgent:     agent,
		TriggerSource:   source,
		Status:          "running",
		StartedAt:       now,
		LastHeartbeat:   now,
		StallTimeoutSec: int(stallTimeout.Seconds()),
		MaxDurationSec:  int(maxDuration.Seconds()),
		Metadata:        make(map[string]interface{}),
	}
}

// SyncProcesses replaces the local tracked process table with a snapshot from a remote HiveMonitor.
// Used by Queen (Coordinator) so its fallback Hive Integrity Loop has live visibility during takeovers.
func (h *HiveMonitor) SyncProcesses(procs []MonitoredProcess) {
	h.mu.Lock()
	defer h.mu.Unlock()

	next := make(map[string]*MonitoredProcess, len(procs))
	for i := range procs {
		p := procs[i]
		if p.Metadata == nil {
			p.Metadata = make(map[string]interface{})
		}
		next[p.ID] = &p
	}
	h.processes = next
}

// MarkIsolated marks a process as isolated so continuous audit does not re-trigger duplicate alerts.
func (h *HiveMonitor) MarkIsolated(id string) {
	h.mu.Lock()
	defer h.mu.Unlock()
	if proc, ok := h.processes[id]; ok && proc.Status == "error" {
		proc.Status = "isolated"
	}
}

// ResolveAgentProcesses transitions isolated/error processes for a remediated agent to terminal "resolved".
// Passing an empty agent string resolves all isolated/error processes.
func (h *HiveMonitor) ResolveAgentProcesses(targetAgent string) int {
	h.mu.Lock()
	defer h.mu.Unlock()

	needle := strings.ToLower(strings.TrimSpace(targetAgent))
	resolved := 0
	now := time.Now()
	for _, p := range h.processes {
		if p.Status != "isolated" && p.Status != "error" {
			continue
		}
		if needle == "" || strings.ToLower(strings.TrimSpace(p.TargetAgent)) == needle {
			p.Status = "resolved"
			p.LastHeartbeat = now
			resolved++
		}
	}
	return resolved
}

// HasUnresolvedFailures reports whether any tracked process is still in "error" or "isolated" state.
func (h *HiveMonitor) HasUnresolvedFailures() bool {
	h.mu.RLock()
	defer h.mu.RUnlock()
	for _, p := range h.processes {
		if p.Status == "error" || p.Status == "isolated" {
			return true
		}
	}
	return false
}

// PruneOldProcesses removes terminal processes ("completed", "resolved") older than ttl.
func (h *HiveMonitor) PruneOldProcesses(ttl time.Duration) int {
	if ttl <= 0 {
		return 0
	}
	h.mu.Lock()
	defer h.mu.Unlock()
	cutoff := time.Now().Add(-ttl)
	removed := 0
	for id, p := range h.processes {
		if (p.Status == "completed" || p.Status == "resolved") && p.LastHeartbeat.Before(cutoff) {
			delete(h.processes, id)
			removed++
		}
	}
	return removed
}

// RecordProcessHeartbeat updates vitality for a specific monitored process.
func (h *HiveMonitor) RecordProcessHeartbeat(id string, metadata map[string]interface{}) error {
	h.mu.Lock()
	defer h.mu.Unlock()

	if h.status == StatusFailed {
		return fmt.Errorf("hive monitor is in failed state; heartbeat rejected")
	}

	proc, ok := h.processes[id]
	if !ok {
		return fmt.Errorf("process %s not found", id)
	}

	proc.LastHeartbeat = time.Now()
	for k, v := range metadata {
		proc.Metadata[k] = v
	}
	return nil
}

// ReportProcessError records an explicit malfunction or error on a monitored process/agent.
func (h *HiveMonitor) ReportProcessError(id, agent, errMsg string) AuditResult {
	h.mu.Lock()
	now := time.Now()
	proc, ok := h.processes[id]
	if !ok {
		proc = &MonitoredProcess{
			ID:            id,
			Name:          "Reported Agent Execution",
			TargetAgent:   agent,
			TriggerSource: TriggerTier3Request,
			StartedAt:     now,
			LastHeartbeat: now,
			Metadata:      make(map[string]interface{}),
		}
		h.processes[id] = proc
	}
	if agent != "" {
		proc.TargetAgent = agent
	}
	proc.Status = "error"
	proc.ErrorMessage = errMsg
	proc.LastHeartbeat = now

	res := AuditResult{
		ProcessID:   proc.ID,
		TargetAgent: proc.TargetAgent,
		Passed:      false,
		RequiresFix: true,
		Reason:      fmt.Sprintf("Agent %s reported error on task %s: %s", proc.TargetAgent, proc.ID, errMsg),
		Timestamp:   now,
	}
	cb := h.onIncident
	h.mu.Unlock()

	if cb != nil {
		cb(Incident{
			ID:          fmt.Sprintf("inc-err-%d", time.Now().UnixNano()),
			Severity:    "CRITICAL",
			Escalation:  EscalationLevelHivePaused,
			Target:      RoleHiveMonitor,
			Description: res.Reason,
			DetectedBy:  RoleHiveMonitor,
			Timestamp:   now,
			Resolved:    false,
		})
	}
	return res
}

// PauseHive implements "Pause Hive Activity Immediately" from core.png.
func (h *HiveMonitor) PauseHive(triggeredBy AgentRole, failedAgent, reason string) HivePauseState {
	h.mu.Lock()
	category := ClassifyAgent(failedAgent)
	remPath := "delegate_fix_to_dev_agent"
	if category == CategoryDevelopmentAgent {
		remPath = "delegate_fix_to_queen"
	}
	h.pauseState = HivePauseState{
		Paused:          true,
		Reason:          reason,
		TriggeredBy:     triggeredBy,
		FailedAgent:     failedAgent,
		FailedCategory:  category,
		RemediationPath: remPath,
		PausedAt:        time.Now(),
	}
	state := h.pauseState
	cb := h.onIncident
	h.mu.Unlock()

	if cb != nil {
		cb(Incident{
			ID:          fmt.Sprintf("inc-pause-%d", time.Now().UnixNano()),
			Severity:    "CRITICAL",
			Escalation:  EscalationLevelHivePaused,
			Target:      RoleHiveMonitor,
			Description: fmt.Sprintf("HIVE PAUSED IMMEDIATELY by %s (failed_agent=%s, category=%s): %s", triggeredBy, failedAgent, category, reason),
			DetectedBy:  triggeredBy,
			Timestamp:   time.Now(),
			Resolved:    false,
		})
	}
	return state
}

// ResumeHive lifts the global hive pause once remediation and re-audit succeed.
func (h *HiveMonitor) ResumeHive(resumedBy AgentRole, reason string) HivePauseState {
	h.mu.Lock()
	h.pauseState.Paused = false
	h.pauseState.ResumedAt = time.Now()
	state := h.pauseState
	cb := h.onIncident
	h.mu.Unlock()

	if cb != nil {
		cb(Incident{
			ID:          fmt.Sprintf("inc-resume-%d", time.Now().UnixNano()),
			Severity:    "INFO",
			Escalation:  EscalationLevelNone,
			Target:      RoleHiveMonitor,
			Description: fmt.Sprintf("Hive activity resumed by %s: %s", resumedBy, reason),
			DetectedBy:  resumedBy,
			ResolvedBy:  resumedBy,
			Timestamp:   time.Now(),
			Resolved:    true,
			Resolution:  reason,
		})
	}
	return state
}

// GetPauseState returns the current hive pause state.
func (h *HiveMonitor) GetPauseState() HivePauseState {
	h.mu.RLock()
	defer h.mu.RUnlock()
	return h.pauseState
}

// IsPaused reports whether hive activity is currently paused.
func (h *HiveMonitor) IsPaused() bool {
	h.mu.RLock()
	defer h.mu.RUnlock()
	return h.pauseState.Paused
}

// AuditProcesses inspects all monitored processes to ensure they run as intended.
// Returns list of audit results, and flags/isolates failing or stalled tasks.
func (h *HiveMonitor) AuditProcesses() ([]AuditResult, error) {
	h.mu.Lock()
	if h.status == StatusFailed {
		reason := h.failureReason
		h.mu.Unlock()
		return nil, fmt.Errorf("cannot audit processes: Hive Monitor is failed (%s)", reason)
	}

	h.auditCount++
	h.lastHeartbeat = time.Now()
	var results []AuditResult
	var incidents []Incident
	now := time.Now()

	for _, proc := range h.processes {
		if proc.Status == "completed" || proc.Status == "resolved" {
			continue
		}

		if proc.Status == "error" {
			res := AuditResult{
				ProcessID:   proc.ID,
				TargetAgent: proc.TargetAgent,
				Passed:      false,
				RequiresFix: true,
				Reason:      fmt.Sprintf("Process %s on agent %s failed: %s", proc.ID, proc.TargetAgent, proc.ErrorMessage),
				Timestamp:   now,
			}
			proc.Status = "isolated"
			incidents = append(incidents, Incident{
				ID:          fmt.Sprintf("inc-%d", time.Now().UnixNano()),
				Severity:    "CRITICAL",
				Escalation:  EscalationLevelHivePaused,
				Target:      RoleHiveMonitor,
				Description: res.Reason,
				DetectedBy:  RoleHiveMonitor,
				Timestamp:   now,
				Resolved:    false,
			})
			results = append(results, res)
			continue
		}

		if proc.Status != "running" {
			continue
		}

		res := AuditResult{
			ProcessID:   proc.ID,
			TargetAgent: proc.TargetAgent,
			Passed:      true,
			Timestamp:   now,
		}

		// Determine effective stall timeout (per-process override or monitor default)
		effectiveStall := h.stallTimeout
		if proc.StallTimeoutSec > 0 {
			effectiveStall = time.Duration(proc.StallTimeoutSec) * time.Second
		}

		// Check for unresponsive or hanging process (> effectiveStall without heartbeat)
		// or exceeding optional wall-clock max duration
		if now.Sub(proc.LastHeartbeat) > effectiveStall {
			res.Passed = false
			res.RequiresFix = true
			res.Reason = fmt.Sprintf("Process %s on agent %s has stalled (no heartbeat for %v, limit=%v)", proc.ID, proc.TargetAgent, now.Sub(proc.LastHeartbeat), effectiveStall)
			proc.Status = "isolated"
			proc.ErrorMessage = res.Reason

			incidents = append(incidents, Incident{
				ID:          fmt.Sprintf("inc-%d", time.Now().UnixNano()),
				Severity:    "WARNING",
				Escalation:  EscalationLevelHivePaused,
				Target:      RoleHiveMonitor,
				Description: res.Reason,
				DetectedBy:  RoleHiveMonitor,
				Timestamp:   now,
				Resolved:    false,
			})
		} else if proc.MaxDurationSec > 0 && now.Sub(proc.StartedAt) > time.Duration(proc.MaxDurationSec)*time.Second {
			maxDur := time.Duration(proc.MaxDurationSec) * time.Second
			res.Passed = false
			res.RequiresFix = true
			res.Reason = fmt.Sprintf("Process %s on agent %s exceeded max duration (%v > %v)", proc.ID, proc.TargetAgent, now.Sub(proc.StartedAt), maxDur)
			proc.Status = "isolated"
			proc.ErrorMessage = res.Reason

			incidents = append(incidents, Incident{
				ID:          fmt.Sprintf("inc-%d", time.Now().UnixNano()),
				Severity:    "WARNING",
				Escalation:  EscalationLevelHivePaused,
				Target:      RoleHiveMonitor,
				Description: res.Reason,
				DetectedBy:  RoleHiveMonitor,
				Timestamp:   now,
				Resolved:    false,
			})
		}

		results = append(results, res)
	}

	cb := h.onIncident
	h.mu.Unlock()

	if cb != nil {
		for _, inc := range incidents {
			cb(inc)
		}
	}

	return results, nil
}

// StartContinuousAudit runs the continuous real-time system audit loop in the background.
// Whenever a malfunction/stall is detected, onError is invoked for each failed AuditResult.
func (h *HiveMonitor) StartContinuousAudit(ctx context.Context, interval time.Duration, onError func(AuditResult)) {
	h.mu.Lock()
	if h.auditRunning {
		h.mu.Unlock()
		return
	}
	h.auditRunning = true
	h.mu.Unlock()

	if interval <= 0 {
		interval = 5 * time.Second
	}

	go func() {
		ticker := time.NewTicker(interval)
		defer ticker.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-h.ctx.Done():
				return
			case <-ticker.C:
				results, err := h.AuditProcesses()
				if err != nil {
					continue
				}
				if onError != nil {
					for _, r := range results {
						if !r.Passed && r.RequiresFix {
							onError(r)
						}
					}
				}
			}
		}
	}()
}

// CompleteProcess marks a monitored process as successfully finished.
func (h *HiveMonitor) CompleteProcess(id string) {
	h.mu.Lock()
	defer h.mu.Unlock()

	if proc, ok := h.processes[id]; ok {
		proc.Status = "completed"
		proc.LastHeartbeat = time.Now()
	}
}

// ListProcesses returns a snapshot of all tracked processes.
func (h *HiveMonitor) ListProcesses() []MonitoredProcess {
	h.mu.RLock()
	defer h.mu.RUnlock()

	list := make([]MonitoredProcess, 0, len(h.processes))
	for _, p := range h.processes {
		list = append(list, *p)
	}
	return list
}

// GetStatus returns the current health status and any failure explanation.
func (h *HiveMonitor) GetStatus() (HealthStatus, string) {
	h.mu.RLock()
	defer h.mu.RUnlock()
	return h.status, h.failureReason
}

// GetHeartbeat generates a heartbeat struct for watchdogs.
func (h *HiveMonitor) GetHeartbeat() Heartbeat {
	h.mu.RLock()
	defer h.mu.RUnlock()

	return Heartbeat{
		Sender:    RoleHiveMonitor,
		Timestamp: time.Now(),
		Status:    h.status,
		Details:   h.failureReason,
		Metrics: map[string]interface{}{
			"processes_count": len(h.processes),
			"audit_count":     h.auditCount,
			"hive_paused":     h.pauseState.Paused,
		},
	}
}

// SimulateIssue causes the Hive Monitor to fail or become unresponsive.
// Used for testing fault detection and self-healing.
func (h *HiveMonitor) SimulateIssue(reason string) {
	h.mu.Lock()
	h.status = StatusFailed
	h.failureReason = reason
	cb := h.onIncident
	h.mu.Unlock()

	if cb != nil {
		cb(Incident{
			ID:          fmt.Sprintf("inc-hive-%d", time.Now().UnixNano()),
			Severity:    "CRITICAL",
			Escalation:  EscalationLevelQueenHiveTakeover,
			Target:      RoleHiveMonitor,
			Description: fmt.Sprintf("Hive Monitor malfunction: %s", reason),
			DetectedBy:  RoleHiveMonitor,
			Timestamp:   time.Now(),
			Resolved:    false,
		})
	}
}

// Recover is called by Queen or Development Agent (or peer SecurityMonitor) to restore Hive Monitor.
func (h *HiveMonitor) Recover(healedBy AgentRole) error {
	h.mu.Lock()
	prevReason := h.failureReason
	h.status = StatusHealthy
	h.failureReason = ""
	h.lastHeartbeat = time.Now()

	// Transition previously isolated/errored processes to terminal "resolved" instead of
	// re-activating dead tasks as "running" (which would re-stall on the next audit window).
	for _, p := range h.processes {
		if p.Status == "isolated" || p.Status == "error" {
			p.Status = "resolved"
			p.LastHeartbeat = time.Now()
		}
	}
	cb := h.onIncident
	h.mu.Unlock()

	if cb != nil {
		cb(Incident{
			ID:          fmt.Sprintf("inc-heal-hive-%d", time.Now().UnixNano()),
			Severity:    "INFO",
			Escalation:  EscalationLevelNone,
			Target:      RoleHiveMonitor,
			Description: fmt.Sprintf("Hive Monitor successfully restored by %s (Previous error: %s)", healedBy, prevReason),
			DetectedBy:  healedBy,
			ResolvedBy:  healedBy,
			Timestamp:   time.Now(),
			Resolved:    true,
			Resolution:  "Audit loop reinitialized and state restored.",
		})
	}

	return nil
}

// Stop shuts down the monitor.
func (h *HiveMonitor) Stop() {
	h.cancel()
}
