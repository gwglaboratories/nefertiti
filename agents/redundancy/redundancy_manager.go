package redundancy

import (
	"context"
	"fmt"
	"sync"
	"time"
)

// RedundancyManager orchestrates the core.png-conformant redundancy & oversight mesh:
// 1. Hive Integrity Monitor: Continuous Real-Time System Audit
// 2. Queen Oversight of Hive Integrity Agent (single fault -> Queen takes over Hive Integrity Loop -> Pause -> Fix -> Re-audit)
// 3. Queen Oversight of Security Agent (missed vulnerability OR security agent vulnerability -> Queen takes over System Security & Hive Integrity Loop -> Pause -> Fix -> Re-audit)
// 4. Dual-fault Queen Emergency Takeover (both monitors compromised/failed)
// 5. Process Error / Malfunction Detected -> Pause Hive Activity Immediately -> Identify Failed Agent:
//    - Standard Agent Error -> Delegate Fix to Development Agent -> Re-Audit
//    - Development Agent Error -> Delegate Fix to Queen -> Queen Resolves Dev Error -> Dev Process -> Re-Audit
type RedundancyManager struct {
	mu           sync.Mutex
	incidentsMu  sync.RWMutex
	HiveMonitor  *HiveMonitor
	SecMonitor   *SecurityMonitorWatchdog
	Queen        *QueenSupervisor
	incidents    []Incident
	currentLevel EscalationLevel
	isRunning    bool
	stopCh       chan struct{}
}

// NewRedundancyManager initializes the monitors and Queen supervisor and wires their callbacks.
func NewRedundancyManager() *RedundancyManager {
	mgr := &RedundancyManager{
		incidents:    make([]Incident, 0),
		currentLevel: EscalationLevelNone,
		stopCh:       make(chan struct{}),
	}

	onIncident := func(inc Incident) {
		mgr.incidentsMu.Lock()
		defer mgr.incidentsMu.Unlock()
		mgr.incidents = append(mgr.incidents, inc)
		mgr.currentLevel = inc.Escalation
	}

	mgr.HiveMonitor = NewHiveMonitor(onIncident)
	mgr.SecMonitor = NewSecurityMonitorWatchdog(mgr.HiveMonitor, onIncident)
	mgr.Queen = NewQueenSupervisor(mgr.HiveMonitor, mgr.SecMonitor, onIncident)

	return mgr
}

// RunSupervisionCycle executes one full arbitration pass conforming to core.png:
// 1. Dual fault (Hive Monitor + Security Agent) -> Queen Emergency Takeover
// 2. Queen Oversight: Problem with Hive Integrity Agent? -> Queen Takes Over Management & Hive Integrity Loop
// 3. Queen Oversight: Missed Vulnerability OR Vulnerability in Security Agent? -> Queen Takes Over System Security & Hive Integrity Loop
// 4. Normal state -> Continuous Real-Time System Audit; on Error/Malfunction Detected -> Pause Hive Immediately -> Identify Failed Agent -> Dev/Queen Fix -> Re-Audit
func (m *RedundancyManager) RunSupervisionCycle() (EscalationLevel, string, error) {
	m.mu.Lock()
	defer m.mu.Unlock()

	hiveIssue, hiveReason := m.Queen.CheckHiveIntegrityOversight()
	secIssue, secReason := m.Queen.CheckSecurityOversight()

	// 1. Dual Fault Check (BOTH Hive Monitor and Security Agent have issues)
	if hiveIssue && secIssue {
		actionLevel := EscalationLevelQueenTakeover
		m.setLevel(actionLevel)
		report, err := m.Queen.ExecuteEmergencyTakeover()
		if err != nil {
			return actionLevel, "", fmt.Errorf("queen emergency takeover failed: %w", err)
		}
		msg := fmt.Sprintf("Queen of the Hive resolved dual fault (Hive paused & re-audited). Hive healed: %v, Sec healed: %v, Processes stabilized: %d",
			report.HiveMonitorHealed, report.SecurityMonitorHealed, report.ProcessesStabilized)
		return actionLevel, msg, nil
	}

	// 2. Queen Oversight: Problem with Hive Integrity Agent?
	if hiveIssue && !secIssue {
		actionLevel := EscalationLevelQueenHiveTakeover
		m.setLevel(actionLevel)
		report, err := m.Queen.ExecuteHiveIntegrityTakeover(hiveReason)
		if err != nil {
			return actionLevel, "", fmt.Errorf("queen hive integrity takeover failed: %w", err)
		}
		msg := fmt.Sprintf("Queen took over Hive Integrity Loop, paused hive, remediated, and restored Hive Monitor (healed=%v, stabilized=%d)",
			report.HiveMonitorHealed, report.ProcessesStabilized)
		return actionLevel, msg, nil
	}

	// 3. Queen Oversight: Missed Vulnerability OR Vulnerability in Security Agent?
	if secIssue && !hiveIssue {
		actionLevel := EscalationLevelQueenSecurityTakeover
		m.setLevel(actionLevel)
		report, err := m.Queen.ExecuteSecurityTakeover(secReason)
		if err != nil {
			return actionLevel, "", fmt.Errorf("queen security takeover failed: %w", err)
		}
		msg := fmt.Sprintf("Queen took over System Security & Hive Integrity Loop, paused hive, remediated, and restored Security Agent (healed=%v)",
			report.SecurityMonitorHealed)
		return actionLevel, msg, nil
	}

	// 4. Normal State: Hive Integrity Monitor Continuous Real-Time System Audit
	m.setLevel(EscalationLevelNone)

	results, err := m.HiveMonitor.AuditProcesses()
	if err != nil {
		return EscalationLevelNone, "", fmt.Errorf("hive process audit error: %w", err)
	}

	// core.png: Error or Malfunction Detected? -> Yes -> Pause Hive Activity Immediately -> Identify Failed Agent -> Fix -> Re-Audit
	for _, r := range results {
		if !r.Passed && r.RequiresFix {
			failedAgent := r.TargetAgent
			if failedAgent == "" {
				failedAgent = "unknown_agent"
			}
			m.HiveMonitor.PauseHive(RoleHiveMonitor, failedAgent, r.Reason)
			rem, remErr := m.Queen.IdentifyFailedAgentAndRemediate(failedAgent, r.Reason)

			var actionLevel EscalationLevel
			if rem.Category == CategoryDevelopmentAgent {
				actionLevel = EscalationLevelQueenDevFix
			} else {
				actionLevel = EscalationLevelDevAgentFix
			}
			m.setLevel(actionLevel)

			if remErr != nil {
				return actionLevel, "", fmt.Errorf("remediation for failed agent %s failed: %w", failedAgent, remErr)
			}

			// Clear isolated process state and resume after successful re-audit
			_ = m.HiveMonitor.Recover(rem.HandledBy)
			m.HiveMonitor.ResumeHive(RoleQueen, rem.Summary)
			return actionLevel, rem.Summary, nil
		}
	}

	// Routine Security Audit
	if _, err := m.SecMonitor.AuditSecurity(); err != nil {
		return EscalationLevelNone, "", fmt.Errorf("security audit error: %w", err)
	}

	return EscalationLevelNone, "All systems nominal. Processes and security healthy.", nil
}

func (m *RedundancyManager) setLevel(lvl EscalationLevel) {
	m.incidentsMu.Lock()
	defer m.incidentsMu.Unlock()
	m.currentLevel = lvl
}

// RunSerialized executes fn while holding the manager's arbitration mutex so external
// HTTP incident handlers and background polling loops never race on pause/remediation state.
func (m *RedundancyManager) RunSerialized(fn func()) {
	m.mu.Lock()
	defer m.mu.Unlock()
	fn()
}

// HandleExternalIncident serializes an external malfunction alert (e.g. from HiveMonitor
// or Security Agent) through the core.png Pause -> Identify -> Fix -> Re-Audit -> Resume flow.
func (m *RedundancyManager) HandleExternalIncident(triggeredBy AgentRole, failedAgent, reason string) (HivePauseState, *RemediationRecord, error) {
	m.mu.Lock()
	defer m.mu.Unlock()

	if triggeredBy == "" {
		triggeredBy = RoleHiveMonitor
	}
	pauseState := m.HiveMonitor.PauseHive(triggeredBy, failedAgent, reason)
	rec, remErr := m.Queen.IdentifyFailedAgentAndRemediate(failedAgent, reason)

	if rec != nil {
		if rec.Category == CategoryDevelopmentAgent {
			m.setLevel(EscalationLevelQueenDevFix)
		} else {
			m.setLevel(EscalationLevelDevAgentFix)
		}
	}

	if remErr == nil && rec != nil && rec.Success && rec.ReAudited {
		m.HiveMonitor.ResolveAgentProcesses(failedAgent)
		m.HiveMonitor.ResumeHive(RoleQueen, rec.Summary)
		m.setLevel(EscalationLevelNone)
	}
	return pauseState, rec, remErr
}

// StartAutoSupervisor runs the supervision cycle at a regular interval in the background.
func (m *RedundancyManager) StartAutoSupervisor(ctx context.Context, interval time.Duration) {
	m.mu.Lock()
	if m.isRunning {
		m.mu.Unlock()
		return
	}
	m.isRunning = true
	m.mu.Unlock()

	ticker := time.NewTicker(interval)
	go func() {
		defer ticker.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-m.stopCh:
				return
			case <-ticker.C:
				_, _, _ = m.RunSupervisionCycle()
			}
		}
	}()
}

// Stop halts background supervision.
func (m *RedundancyManager) Stop() {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.isRunning {
		close(m.stopCh)
		m.isRunning = false
	}
}

// GetIncidents returns a copy of all recorded incidents.
func (m *RedundancyManager) GetIncidents() []Incident {
	m.incidentsMu.RLock()
	defer m.incidentsMu.RUnlock()
	res := make([]Incident, len(m.incidents))
	copy(res, m.incidents)
	return res
}

// GetCurrentLevel returns the current escalation level.
func (m *RedundancyManager) GetCurrentLevel() EscalationLevel {
	m.incidentsMu.RLock()
	defer m.incidentsMu.RUnlock()
	return m.currentLevel
}
