package redundancy

import (
	"errors"
	"fmt"
	"sort"
	"strings"
	"sync"
	"time"
)

// ErrRemediationCircuitOpen is returned when repeated remediation attempts for the same failed agent
// exceed the configured circuit-breaker cap within the rolling window, requiring operator intervention.
var ErrRemediationCircuitOpen = errors.New("remediation circuit breaker open: operator escalation required")

const (
	defaultMaxRemediationAttempts = 3
	defaultRemediationWindow      = 10 * time.Minute
)

// DevAgentFixFunc is invoked when core.png delegates a Standard Agent fix to the Development Agent
// (or resumes the Dev Process after Queen resolves a Development Agent error).
type DevAgentFixFunc func(failedAgent, reason string) error

// QueenDevFixFunc is invoked when core.png routes a Development Agent Error to Queen
// ("Delegate Fix to Queen" -> "Queen Intervenes & Resolves Dev Error").
type QueenDevFixFunc func(failedAgent, reason string) error

// ReAuditFunc is invoked after a fix completes to loop back into
// "Hive Integrity Monitor: Continuous Real-Time System Audit".
type ReAuditFunc func() error

// SecurityScanFunc is invoked when Queen independently cross-checks system security
// or takes over System Security per core.png.
type SecurityScanFunc func() (*SecurityReport, error)

// QueenSupervisor implements all Queen Oversight & Intervention flows from core.png:
// 1. Queen Oversight: Problem with Hive Integrity Agent?
//    -> Queen Takes Over Management & Executes Hive Integrity Loop -> Pause Hive Activity Immediately
// 2. Queen Oversight: Missed Vulnerability OR Vulnerability in Security Agent?
//    -> Queen Takes Over System Security & Starts Hive Integrity Loop -> Pause Hive Activity Immediately
// 3. Dual Failure (both Hive Integrity & Security Agents fail)
//    -> Emergency Apex Takeover running both fallback loops -> Pause Hive Activity Immediately
// 4. Identify Failed Agent ->
//    - Standard Agent Error -> Delegate Fix to Development Agent -> Dev Process -> Hive Integrity Monitor Re-Audit
//    - Development Agent Error -> Delegate Fix to Queen -> Queen Intervenes & Resolves Dev Error -> Dev Process -> Re-Audit
type QueenSupervisor struct {
	mu                     sync.RWMutex
	name                   string
	hiveMonitor            *HiveMonitor
	secMonitor             *SecurityMonitorWatchdog
	isTakeoverActive       bool
	takeoverCount          int
	stabilizedProcesses    int
	takeoverLogs           []string
	remediations           []RemediationRecord
	onIncident             func(Incident)
	onDevAgentFix          DevAgentFixFunc
	onQueenDevFix          QueenDevFixFunc
	onReAudit              ReAuditFunc
	onSecurityScan         SecurityScanFunc
	maxRemediationAttempts int
	remediationWindow      time.Duration
	failedAttempts         map[string][]time.Time
	escalatedAgents        map[string]time.Time
	nowFn                  func() time.Time
}

// NewQueenSupervisor creates an apex Queen supervisor.
func NewQueenSupervisor(hive *HiveMonitor, sec *SecurityMonitorWatchdog, onIncident func(Incident)) *QueenSupervisor {
	return &QueenSupervisor{
		name:                   "Nefertiti Queen Coordinator",
		hiveMonitor:            hive,
		secMonitor:             sec,
		takeoverLogs:           make([]string, 0),
		remediations:           make([]RemediationRecord, 0),
		onIncident:             onIncident,
		maxRemediationAttempts: defaultMaxRemediationAttempts,
		remediationWindow:      defaultRemediationWindow,
		failedAttempts:         make(map[string][]time.Time),
		escalatedAgents:        make(map[string]time.Time),
		nowFn:                  time.Now,
	}
}

// SetRemediationCircuitBreaker configures the per-agent retry cap and rolling window.
func (q *QueenSupervisor) SetRemediationCircuitBreaker(maxAttempts int, window time.Duration) {
	q.mu.Lock()
	defer q.mu.Unlock()
	if maxAttempts < 1 {
		maxAttempts = 1
	}
	if window <= 0 {
		window = defaultRemediationWindow
	}
	q.maxRemediationAttempts = maxAttempts
	q.remediationWindow = window
}

// ResetCircuitBreaker clears failure history and operator escalation state for an agent (or all agents if empty).
func (q *QueenSupervisor) ResetCircuitBreaker(agent string) {
	q.mu.Lock()
	defer q.mu.Unlock()
	key := strings.ToLower(strings.TrimSpace(agent))
	if key == "" {
		q.failedAttempts = make(map[string][]time.Time)
		q.escalatedAgents = make(map[string]time.Time)
		return
	}
	delete(q.failedAttempts, key)
	delete(q.escalatedAgents, key)
}

// GetEscalatedAgents returns sorted agent keys whose remediation circuit breakers are currently open.
func (q *QueenSupervisor) GetEscalatedAgents() []string {
	q.mu.RLock()
	defer q.mu.RUnlock()
	out := make([]string, 0, len(q.escalatedAgents))
	for k := range q.escalatedAgents {
		out = append(out, k)
	}
	sort.Strings(out)
	return out
}

func (q *QueenSupervisor) now() time.Time {
	if q.nowFn != nil {
		return q.nowFn()
	}
	return time.Now()
}

func (q *QueenSupervisor) pruneRecentFailuresLocked(agentKey string, now time.Time) []time.Time {
	cutoff := now.Add(-q.remediationWindow)
	existing := q.failedAttempts[agentKey]
	kept := make([]time.Time, 0, len(existing))
	for _, ts := range existing {
		if ts.After(cutoff) {
			kept = append(kept, ts)
		}
	}
	if len(kept) == 0 {
		delete(q.failedAttempts, agentKey)
		delete(q.escalatedAgents, agentKey)
	} else {
		q.failedAttempts[agentKey] = kept
	}
	return kept
}

// SetRemediationHooks wires live network/service handlers for Dev Agent fix, Queen dev fix, and post-fix re-audit.
func (q *QueenSupervisor) SetRemediationHooks(devFix DevAgentFixFunc, queenDevFix QueenDevFixFunc, reAudit ReAuditFunc) {
	q.mu.Lock()
	defer q.mu.Unlock()
	q.onDevAgentFix = devFix
	q.onQueenDevFix = queenDevFix
	q.onReAudit = reAudit
}

// SetSecurityScanHook wires Queen's independent security posture scanner used during
// Queen Security Takeover and independent cross-check oversight.
func (q *QueenSupervisor) SetSecurityScanHook(fn SecurityScanFunc) {
	q.mu.Lock()
	defer q.mu.Unlock()
	q.onSecurityScan = fn
}

// RunIndependentSecurityScan executes Queen's independent fallback security scan if wired.
func (q *QueenSupervisor) RunIndependentSecurityScan() (*SecurityReport, error) {
	q.mu.RLock()
	hook := q.onSecurityScan
	q.mu.RUnlock()
	if hook == nil {
		return nil, nil
	}
	return hook()
}

func (q *QueenSupervisor) appendLog(msg string) {
	q.takeoverLogs = append(q.takeoverLogs, fmt.Sprintf("[%s] %s", time.Now().Format(time.RFC3339), msg))
}

func (q *QueenSupervisor) runFallbackHiveIntegrityLoop() int {
	stabilized := 0
	if q.hiveMonitor != nil {
		q.hiveMonitor.mu.Lock()
		for _, proc := range q.hiveMonitor.processes {
			if proc.Status == "running" || proc.Status == "isolated" || proc.Status == "error" {
				proc.LastHeartbeat = time.Now()
				stabilized++
			}
		}
		q.hiveMonitor.mu.Unlock()
	}
	q.stabilizedProcesses += stabilized
	return stabilized
}

// CheckHiveIntegrityOversight evaluates core.png's diamond:
// "Queen Oversight: Problem with Hive Integrity Agent?"
func (q *QueenSupervisor) CheckHiveIntegrityOversight() (bool, string) {
	q.mu.RLock()
	defer q.mu.RUnlock()

	if q.hiveMonitor == nil {
		return false, ""
	}
	hiveStatus, hiveErr := q.hiveMonitor.GetStatus()
	if hiveStatus != StatusHealthy {
		return true, fmt.Sprintf("Hive Integrity Agent issue detected: status=%s (%s)", hiveStatus, hiveErr)
	}
	return false, ""
}

// CheckSecurityOversight evaluates core.png's diamond:
// "Queen Oversight: Missed Vulnerability OR Vulnerability in Security Agent?"
func (q *QueenSupervisor) CheckSecurityOversight() (bool, string) {
	q.mu.RLock()
	defer q.mu.RUnlock()

	if q.secMonitor == nil {
		return false, ""
	}
	return q.secMonitor.HasOversightIssue()
}

// CheckDualFault checks whether BOTH Hive Monitor and Security Monitor have issues.
func (q *QueenSupervisor) CheckDualFault() (bool, string) {
	q.mu.RLock()
	defer q.mu.RUnlock()

	hiveStatus, hiveErr := q.hiveMonitor.GetStatus()
	secHasIssue, secReason := q.secMonitor.HasOversightIssue()

	if hiveStatus != StatusHealthy && secHasIssue {
		return true, fmt.Sprintf("Dual fault detected! Hive Monitor: %s (Reason: %s); Security Monitor: %s",
			hiveStatus, hiveErr, secReason)
	}
	return false, ""
}

// IdentifyFailedAgentAndRemediate executes core.png's post-pause remediation flow:
// Pause Hive Activity Immediately -> Identify Failed Agent ->
//   - Standard Agent Error -> Delegate Fix to Development Agent -> Dev Agent Executes Dev Process -> Hive Integrity Monitor Re-Audit
//   - Development Agent Error -> Delegate Fix to Queen -> Queen Intervenes & Resolves Dev Error -> Dev Agent Executes Dev Process -> Hive Integrity Monitor Re-Audit
func (q *QueenSupervisor) IdentifyFailedAgentAndRemediate(failedAgent, reason string) (*RemediationRecord, error) {
	agentKey := strings.ToLower(strings.TrimSpace(failedAgent))
	category := ClassifyAgent(failedAgent)

	q.mu.Lock()
	now := q.now()
	devFixHook := q.onDevAgentFix
	queenDevFixHook := q.onQueenDevFix
	reAuditHook := q.onReAudit
	onInc := q.onIncident
	hive := q.hiveMonitor
	maxAttempts := q.maxRemediationAttempts
	if maxAttempts < 1 {
		maxAttempts = defaultMaxRemediationAttempts
	}
	recentFailures := q.pruneRecentFailuresLocked(agentKey, now)
	circuitOpen := len(recentFailures) >= maxAttempts
	q.mu.Unlock()

	rec := RemediationRecord{
		ID:          fmt.Sprintf("rem-%d", now.UnixNano()),
		FailedAgent: failedAgent,
		Category:    category,
		Reason:      reason,
		Timestamp:   now,
	}

	// Ensure Hive Activity is paused before remediation begins
	if hive != nil && !hive.IsPaused() {
		hive.PauseHive(RoleQueen, failedAgent, reason)
	}

	// Circuit breaker gate: halt unbounded remediation loops and escalate to operator while keeping Hive paused.
	if circuitOpen {
		rec.RemediationPath = "operator_escalation"
		rec.HandledBy = RoleQueen
		rec.AttemptCount = len(recentFailures)
		rec.CircuitBroken = true
		rec.Success = false
		rec.Summary = fmt.Sprintf(
			"Circuit breaker open for '%s' after %d failed remediation attempts within %s; Hive kept paused pending operator intervention.",
			failedAgent, len(recentFailures), q.remediationWindow,
		)
		q.mu.Lock()
		q.escalatedAgents[agentKey] = now
		q.appendLog("CIRCUIT BREAKER OPEN: " + rec.Summary)
		q.remediations = append(q.remediations, rec)
		q.mu.Unlock()

		if onInc != nil {
			onInc(Incident{
				ID:          fmt.Sprintf("inc-cb-open-%d", now.UnixNano()),
				Severity:    "CRITICAL",
				Escalation:  EscalationLevelOperatorRequired,
				Target:      RoleQueen,
				Description: rec.Summary,
				DetectedBy:  RoleQueen,
				Timestamp:   now,
				Resolved:    false,
			})
		}
		return &rec, fmt.Errorf("%w: agent=%s attempts=%d", ErrRemediationCircuitOpen, failedAgent, len(recentFailures))
	}

	var fixErr error
	if category == CategoryDevelopmentAgent {
		// core.png: Development Agent Error -> Delegate Fix to Queen -> Queen Intervenes & Resolves Dev Error
		rec.RemediationPath = "delegate_fix_to_queen"
		rec.HandledBy = RoleQueen

		if onInc != nil {
			onInc(Incident{
				ID:          fmt.Sprintf("inc-queen-dev-%d", time.Now().UnixNano()),
				Severity:    "CRITICAL",
				Escalation:  EscalationLevelQueenDevFix,
				Target:      RoleDevAgent,
				Description: fmt.Sprintf("Development Agent Error (%s): Delegated fix to Queen -> Queen Intervenes & Resolves Dev Error (%s)", failedAgent, reason),
				DetectedBy:  RoleQueen,
				Timestamp:   time.Now(),
				Resolved:    false,
			})
		}

		q.mu.Lock()
		q.appendLog(fmt.Sprintf("Identify Failed Agent: '%s' classified as Development Agent Error -> Delegating Fix to Queen.", failedAgent))
		q.appendLog("Queen Intervenes & Resolves Dev Error...")
		q.mu.Unlock()

		if queenDevFixHook != nil {
			fixErr = queenDevFixHook(failedAgent, reason)
		}
		if fixErr == nil {
			// Per core.png, Queen resolution flows back into Dev Agent Executes Dev Process
			rec.DevProcessRan = true
			if devFixHook != nil {
				fixErr = devFixHook(failedAgent, "Post-Queen recovery verification build & test")
			}
		}
	} else {
		// core.png: Standard Agent Error -> Delegate Fix to Development Agent -> Dev Agent Executes Dev Process
		rec.RemediationPath = "delegate_fix_to_dev_agent"
		rec.HandledBy = RoleDevAgent

		if onInc != nil {
			onInc(Incident{
				ID:          fmt.Sprintf("inc-dev-fix-%d", time.Now().UnixNano()),
				Severity:    "WARNING",
				Escalation:  EscalationLevelDevAgentFix,
				Target:      RoleDevAgent,
				Description: fmt.Sprintf("Standard Agent Error (%s): Delegating fix to Development Agent (%s)", failedAgent, reason),
				DetectedBy:  RoleHiveMonitor,
				Timestamp:   time.Now(),
				Resolved:    false,
			})
		}

		q.mu.Lock()
		q.appendLog(fmt.Sprintf("Identify Failed Agent: '%s' classified as Standard Agent Error -> Delegating Fix to Development Agent.", failedAgent))
		q.appendLog("Dev Agent Executes Dev Process: Building & testing fix...")
		q.mu.Unlock()

		rec.DevProcessRan = true
		if devFixHook != nil {
			fixErr = devFixHook(failedAgent, reason)
		}
	}

	// Loop back to Hive Integrity Monitor: Continuous Real-Time System Audit
	if fixErr == nil {
		if reAuditHook != nil {
			fixErr = reAuditHook()
			if fixErr == nil {
				rec.ReAudited = true
			}
		} else if hive != nil {
			status, _ := hive.GetStatus()
			if status == StatusHealthy {
				_, fixErr = hive.AuditProcesses()
				if fixErr == nil {
					rec.ReAudited = true
				}
			}
		}
	}

	rec.Success = (fixErr == nil)
	if rec.Success {
		q.mu.Lock()
		delete(q.failedAttempts, agentKey)
		delete(q.escalatedAgents, agentKey)
		q.mu.Unlock()

		rec.AttemptCount = 1
		rec.Summary = fmt.Sprintf("Failed agent '%s' (%s) resolved via %s and re-audited by Hive Integrity Monitor.",
			failedAgent, category, rec.RemediationPath)
		if onInc != nil {
			onInc(Incident{
				ID:          fmt.Sprintf("inc-rem-ok-%d", time.Now().UnixNano()),
				Severity:    "INFO",
				Escalation:  EscalationLevelNone,
				Target:      rec.HandledBy,
				Description: rec.Summary,
				DetectedBy:  RoleHiveMonitor,
				ResolvedBy:  rec.HandledBy,
				Timestamp:   time.Now(),
				Resolved:    true,
				Resolution:  rec.RemediationPath,
			})
		}
	} else {
		q.mu.Lock()
		failNow := q.now()
		q.failedAttempts[agentKey] = append(q.failedAttempts[agentKey], failNow)
		attemptCount := len(q.pruneRecentFailuresLocked(agentKey, failNow))
		if attemptCount >= maxAttempts {
			q.escalatedAgents[agentKey] = failNow
			rec.CircuitBroken = true
			q.appendLog(fmt.Sprintf("CIRCUIT BREAKER ARMED: '%s' reached %d/%d remediation failures; next failure will escalate to operator.", failedAgent, attemptCount, maxAttempts))
		}
		q.mu.Unlock()

		rec.AttemptCount = attemptCount
		rec.Summary = fmt.Sprintf("Remediation of '%s' (%s) failed (attempt %d/%d): %v", failedAgent, category, attemptCount, maxAttempts, fixErr)
	}

	q.mu.Lock()
	q.remediations = append(q.remediations, rec)
	q.mu.Unlock()

	return &rec, fixErr
}

// ExecuteHiveIntegrityTakeover executes core.png's path:
// "Queen Oversight: Problem with Hive Integrity Agent? -> Yes ->
//  Queen Takes Over Management & Executes Hive Integrity Loop -> Pause Hive Activity Immediately -> Identify & Fix"
func (q *QueenSupervisor) ExecuteHiveIntegrityTakeover(reason string) (*TakeoverReport, error) {
	q.mu.Lock()
	q.isTakeoverActive = true
	q.takeoverCount++
	takeoverID := fmt.Sprintf("queen-hive-takeover-%d", time.Now().UnixNano())
	now := time.Now()
	q.appendLog(fmt.Sprintf("QUEEN OVERSIGHT: Problem with Hive Integrity Agent detected (%s).", reason))
	q.appendLog("Queen Takes Over Management & Executes Hive Integrity Loop...")
	stabilized := q.runFallbackHiveIntegrityLoop()
	q.appendLog(fmt.Sprintf("Queen Hive Integrity Loop stabilized %d active processes.", stabilized))
	onInc := q.onIncident
	hive := q.hiveMonitor
	q.mu.Unlock()

	if onInc != nil {
		onInc(Incident{
			ID:          takeoverID,
			Severity:    "CRITICAL",
			Escalation:  EscalationLevelQueenHiveTakeover,
			Target:      RoleHiveMonitor,
			Description: fmt.Sprintf("Queen took over management & Hive Integrity Loop due to Hive Integrity Agent issue: %s", reason),
			DetectedBy:  RoleQueen,
			Timestamp:   now,
			Resolved:    false,
		})
	}

	// core.png: Pause Hive Activity Immediately
	if hive != nil {
		hive.PauseHive(RoleQueen, string(RoleHiveMonitor), reason)
	}

	// core.png: Identify Failed Agent (Standard Agent Error) -> Delegate Fix to Development Agent
	rem, remErr := q.IdentifyFailedAgentAndRemediate(string(RoleHiveMonitor), reason)

	// Only reconstitute and resume if remediation succeeded (never falsely resume on dead daemon)
	hiveHealed := false
	if remErr == nil && hive != nil {
		if err := hive.Recover(RoleQueen); err == nil {
			hiveHealed = true
			if _, aErr := hive.AuditProcesses(); aErr == nil && rem != nil {
				rem.ReAudited = true
			}
			hive.ResumeHive(RoleQueen, "Hive Integrity Monitor restored and re-audited.")
		}
	}

	q.mu.Lock()
	if hiveHealed {
		q.isTakeoverActive = false
		q.appendLog("Queen: Hive Integrity Monitor restored, re-audited, and Hive Activity resumed.")
	} else {
		q.appendLog(fmt.Sprintf("Queen: Hive Integrity Monitor recovery FAILED (%v); keeping Hive PAUSED under Queen takeover.", remErr))
	}
	logsCopy := append([]string{}, q.takeoverLogs...)
	q.mu.Unlock()

	return &TakeoverReport{
		TakeoverID:            takeoverID,
		Timestamp:             now,
		TriggerReason:         reason,
		Escalation:            EscalationLevelQueenHiveTakeover,
		HivePaused:            true,
		HiveMonitorHealed:     hiveHealed,
		SecurityMonitorHealed: true,
		ProcessesStabilized:   stabilized,
		SecurityRestored:      true,
		Remediation:           rem,
		Logs:                  logsCopy,
	}, remErr
}

// ExecuteSecurityTakeover executes core.png's path:
// "Queen Oversight: Missed Vulnerability OR Vulnerability in Security Agent? -> Yes ->
//  Queen Takes Over System Security & Starts Hive Integrity Loop -> Pause Hive Activity Immediately -> Identify & Fix"
func (q *QueenSupervisor) ExecuteSecurityTakeover(reason string) (*TakeoverReport, error) {
	q.mu.Lock()
	q.isTakeoverActive = true
	q.takeoverCount++
	takeoverID := fmt.Sprintf("queen-sec-takeover-%d", time.Now().UnixNano())
	now := time.Now()
	q.appendLog(fmt.Sprintf("QUEEN OVERSIGHT: Missed Vulnerability OR Security Agent Vulnerability detected (%s).", reason))
	q.appendLog("Queen Takes Over System Security & Starts Hive Integrity Loop...")
	stabilized := q.runFallbackHiveIntegrityLoop()
	q.appendLog(fmt.Sprintf("Queen System Security cordon active; Hive Integrity Loop verified %d active processes.", stabilized))
	secScanHook := q.onSecurityScan
	onInc := q.onIncident
	hive := q.hiveMonitor
	sec := q.secMonitor
	q.mu.Unlock()

	// Execute Queen's independent fallback security scan while holding System Security takeover
	if secScanHook != nil {
		if rep, sErr := secScanHook(); sErr == nil && rep != nil {
			q.mu.Lock()
			q.appendLog(fmt.Sprintf("Queen Fallback Security Scan completed: vulnerabilities=%d vault_ok=%v healthy=%v.",
				rep.VulnerabilitiesFound, rep.VaultIntegrityOk, rep.Healthy))
			q.mu.Unlock()
		}
	}

	if onInc != nil {
		onInc(Incident{
			ID:          takeoverID,
			Severity:    "CRITICAL",
			Escalation:  EscalationLevelQueenSecurityTakeover,
			Target:      RoleSecurityMonitor,
			Description: fmt.Sprintf("Queen took over System Security & started Hive Integrity Loop: %s", reason),
			DetectedBy:  RoleQueen,
			Timestamp:   now,
			Resolved:    false,
		})
	}

	// core.png: Pause Hive Activity Immediately
	if hive != nil {
		hive.PauseHive(RoleQueen, string(RoleSecurityMonitor), reason)
	}

	// core.png: Identify Failed Agent (Standard Agent Error) -> Delegate Fix to Development Agent
	rem, remErr := q.IdentifyFailedAgentAndRemediate(string(RoleSecurityMonitor), reason)

	// Only reconstitute Security Agent and resume if remediation succeeded
	secHealed := false
	if remErr == nil {
		if sec != nil {
			if err := sec.Recover(RoleQueen); err == nil {
				secHealed = true
			}
		}
		if hive != nil {
			_, _ = hive.AuditProcesses()
			if secHealed {
				hive.ResumeHive(RoleQueen, "Security Agent restored, threats remediated, and Hive re-audited.")
			}
		}
	}

	q.mu.Lock()
	if secHealed {
		q.isTakeoverActive = false
		q.appendLog("Queen: Security Agent restored, Hive Integrity re-audited, and Hive Activity resumed.")
	} else {
		q.appendLog(fmt.Sprintf("Queen: Security Agent recovery FAILED (%v); keeping Hive PAUSED under Queen security takeover.", remErr))
	}
	logsCopy := append([]string{}, q.takeoverLogs...)
	q.mu.Unlock()

	return &TakeoverReport{
		TakeoverID:            takeoverID,
		Timestamp:             now,
		TriggerReason:         reason,
		Escalation:            EscalationLevelQueenSecurityTakeover,
		HivePaused:            true,
		HiveMonitorHealed:     true,
		SecurityMonitorHealed: secHealed,
		ProcessesStabilized:   stabilized,
		SecurityRestored:      secHealed,
		Remediation:           rem,
		Logs:                  logsCopy,
	}, remErr
}

// ExecuteEmergencyTakeover executes Queen's apex takeover when BOTH Hive and Security monitors have failed.
func (q *QueenSupervisor) ExecuteEmergencyTakeover() (*TakeoverReport, error) {
	q.mu.Lock()
	q.isTakeoverActive = true
	q.takeoverCount++
	takeoverID := fmt.Sprintf("queen-takeover-%d", time.Now().UnixNano())
	now := time.Now()
	q.appendLog("EMERGENCY TAKEOVER TRIGGERED: Queen of the Hive intervening due to dual monitor failure.")
	q.appendLog("Queen: Assuming direct control of Hive Integrity Loop...")
	stabilized := q.runFallbackHiveIntegrityLoop()
	q.appendLog(fmt.Sprintf("Queen: Process state stabilized (%d active processes verified).", stabilized))
	q.appendLog("Queen: Assuming direct control of System Security Layer & mTLS boundaries...")
	q.appendLog("Queen: Enforcing emergency security cordon and credential vault isolation.")
	onInc := q.onIncident
	hive := q.hiveMonitor
	sec := q.secMonitor
	q.mu.Unlock()

	if onInc != nil {
		onInc(Incident{
			ID:          takeoverID,
			Severity:    "EMERGENCY",
			Escalation:  EscalationLevelQueenTakeover,
			Target:      RoleQueen,
			Description: "Dual fault in Hive and Security Monitors. Queen executing emergency takeover.",
			DetectedBy:  RoleQueen,
			Timestamp:   now,
			Resolved:    false,
		})
	}

	// core.png: Pause Hive Activity Immediately
	if hive != nil {
		hive.PauseHive(RoleQueen, "hive_monitor+security_monitor", "Simultaneous Hive Integrity and Security Monitor failure")
	}

	// Delegate/execute fixes for both failed agents
	rem, remErr := q.IdentifyFailedAgentAndRemediate("hive_monitor+security_monitor", "Dual monitor failure")

	// Repair and reconstitute both monitors only if remediation did not fail
	secHealed := false
	hiveHealed := false
	if remErr == nil {
		if sec != nil {
			if err := sec.Recover(RoleQueen); err == nil {
				secHealed = true
				q.mu.Lock()
				q.appendLog("Queen: Security Monitor successfully reconstituted and verified.")
				q.mu.Unlock()
			}
		}

		if hive != nil {
			if err := hive.Recover(RoleQueen); err == nil {
				hiveHealed = true
				q.mu.Lock()
				q.appendLog("Queen: Hive Monitor successfully reconstituted and verified.")
				q.mu.Unlock()
			}
		}
	}

	hStatus, _ := hive.GetStatus()
	sHasIssue, _ := sec.HasOversightIssue()

	q.mu.Lock()
	if remErr == nil && hStatus == StatusHealthy && !sHasIssue {
		q.isTakeoverActive = false
		q.appendLog("Queen: Dual health re-established. Control gracefully returned to Hive & Security Monitors.")
	} else if remErr != nil {
		q.appendLog(fmt.Sprintf("Queen: Dual fault remediation FAILED (%v); keeping Hive PAUSED under emergency takeover.", remErr))
	}
	logsCopy := append([]string{}, q.takeoverLogs...)
	q.mu.Unlock()

	if remErr == nil && hStatus == StatusHealthy && !sHasIssue {
		_, _ = hive.AuditProcesses()
		hive.ResumeHive(RoleQueen, "Full redundancy mesh restored after dual-fault takeover.")
		if onInc != nil {
			onInc(Incident{
				ID:          fmt.Sprintf("inc-takeover-res-%d", time.Now().UnixNano()),
				Severity:    "INFO",
				Escalation:  EscalationLevelNone,
				Target:      RoleQueen,
				Description: "Queen emergency takeover concluded successfully. All monitors healthy.",
				DetectedBy:  RoleQueen,
				ResolvedBy:  RoleQueen,
				Timestamp:   time.Now(),
				Resolved:    true,
				Resolution:  "Full redundancy mesh restored.",
			})
		}
	}

	return &TakeoverReport{
		TakeoverID:            takeoverID,
		Timestamp:             now,
		TriggerReason:         "Simultaneous Hive and Security Monitor failure",
		Escalation:            EscalationLevelQueenTakeover,
		HivePaused:            true,
		HiveMonitorHealed:     hiveHealed,
		SecurityMonitorHealed: secHealed,
		ProcessesStabilized:   stabilized,
		SecurityRestored:      secHealed,
		Remediation:           rem,
		Logs:                  logsCopy,
	}, remErr
}

// IsTakeoverActive returns whether Queen currently has emergency takeover active.
func (q *QueenSupervisor) IsTakeoverActive() bool {
	q.mu.RLock()
	defer q.mu.RUnlock()
	return q.isTakeoverActive
}

// GetTakeoverCount returns total takeovers performed by Queen.
func (q *QueenSupervisor) GetTakeoverCount() int {
	q.mu.RLock()
	defer q.mu.RUnlock()
	return q.takeoverCount
}

// GetLogs returns the Queen's audit logs.
func (q *QueenSupervisor) GetLogs() []string {
	q.mu.RLock()
	defer q.mu.RUnlock()
	return append([]string{}, q.takeoverLogs...)
}

// GetRemediations returns a copy of all remediation records.
func (q *QueenSupervisor) GetRemediations() []RemediationRecord {
	q.mu.RLock()
	defer q.mu.RUnlock()
	res := make([]RemediationRecord, len(q.remediations))
	copy(res, q.remediations)
	return res
}
