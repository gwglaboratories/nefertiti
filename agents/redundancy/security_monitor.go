package redundancy

import (
	"fmt"
	"strings"
	"sync"
	"time"
)

// SecurityMonitorWatchdog implements the Network Security Agent monitoring state.
// Per core.png, Queen directly monitors this agent for either:
// 1. A missed vulnerability, OR
// 2. A vulnerability/malfunction in the Security Agent itself.
// It also retains peer watchdog capability over Hive Monitor as defense-in-depth.
type SecurityMonitorWatchdog struct {
	mu                    sync.RWMutex
	name                  string
	status                HealthStatus
	failureReason         string
	missedVulnerabilities []string
	findings              map[string]*SecurityFinding
	lastReport            *SecurityReport
	scanHook              func() (*SecurityReport, error)
	hiveMonitor           *HiveMonitor
	remediationsCount     int
	securityScans         int
	onIncident            func(Incident)
}

// NewSecurityMonitorWatchdog creates a new SecurityMonitor watchdog.
func NewSecurityMonitorWatchdog(hive *HiveMonitor, onIncident func(Incident)) *SecurityMonitorWatchdog {
	return &SecurityMonitorWatchdog{
		name:                  "Jacques Security Monitor",
		status:                StatusHealthy,
		missedVulnerabilities: make([]string, 0),
		findings:              make(map[string]*SecurityFinding),
		hiveMonitor:           hive,
		onIncident:            onIncident,
	}
}

// SetScanHook registers an active host/mesh security scanner callback used by AuditSecurity.
func (s *SecurityMonitorWatchdog) SetScanHook(fn func() (*SecurityReport, error)) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.scanHook = fn
}

// RecordFinding adds or updates a detected security vulnerability finding.
func (s *SecurityMonitorWatchdog) RecordFinding(f SecurityFinding) SecurityFinding {
	s.mu.Lock()
	defer s.mu.Unlock()
	if f.ID == "" {
		f.ID = fmt.Sprintf("vuln-%d", time.Now().UnixNano())
	}
	if f.Status == "" {
		f.Status = "open"
	}
	if f.DetectedAt.IsZero() {
		f.DetectedAt = time.Now()
	}
	copyF := f
	s.findings[f.ID] = &copyF
	return copyF
}

// MarkFindingRemediating records that a finding has been delegated to Routa for remediation.
// Never downgrades a finding that has already been marked "remediated" (prevents callback/sync-response races).
func (s *SecurityMonitorWatchdog) MarkFindingRemediating(id, taskID string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	f, ok := s.findings[id]
	if !ok {
		return false
	}
	if f.Status == "remediated" {
		return false
	}
	f.Status = "remediating"
	if taskID != "" {
		f.RemediationTaskID = taskID
	}
	return true
}

// GetFinding returns a copy of a single tracked finding by ID, if present.
func (s *SecurityMonitorWatchdog) GetFinding(id string) (SecurityFinding, bool) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	f, ok := s.findings[id]
	if !ok {
		return SecurityFinding{}, false
	}
	return *f, true
}

// MarkFindingOpen reverts a finding back to open status (e.g., if Vault pre-check or Routa dispatch failed).
func (s *SecurityMonitorWatchdog) MarkFindingOpen(id string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	f, ok := s.findings[id]
	if !ok {
		return false
	}
	if f.Status == "remediating" {
		f.Status = "open"
		f.RemediationTaskID = ""
		return true
	}
	return false
}

// MarkFindingRemediationFailed reverts a failed remediation back to "open" while preserving
// the failure reason and task ID for diagnostics, instead of falsely marking it "remediated".
func (s *SecurityMonitorWatchdog) MarkFindingRemediationFailed(id, taskID, reason string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	f, ok := s.findings[id]
	if !ok {
		return false
	}
	if f.Status == "remediated" {
		return false
	}
	f.Status = "open"
	if taskID != "" {
		f.RemediationTaskID = taskID
	}
	if strings.TrimSpace(reason) != "" {
		f.RemediationReport = fmt.Sprintf("Remediation failed: %s", strings.TrimSpace(reason))
	}
	f.RemediatedAt = time.Time{}
	return true
}

// MarkFindingRemediated records the final remediation report returned by Routa's Security Trigger branch.
func (s *SecurityMonitorWatchdog) MarkFindingRemediated(id, taskID, report string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	f, ok := s.findings[id]
	if !ok {
		if id == "" {
			id = fmt.Sprintf("vuln-rem-%d", time.Now().UnixNano())
		}
		f = &SecurityFinding{
			ID:         id,
			Severity:   "MEDIUM",
			Category:   "remediation",
			Title:      "Delegated Security Remediation",
			DetectedAt: time.Now(),
		}
		s.findings[id] = f
	}
	f.Status = "remediated"
	if taskID != "" {
		f.RemediationTaskID = taskID
	}
	f.RemediationReport = report
	f.RemediatedAt = time.Now()
	return true
}

// ListFindings returns a snapshot of all tracked security findings.
func (s *SecurityMonitorWatchdog) ListFindings() []SecurityFinding {
	s.mu.RLock()
	defer s.mu.RUnlock()
	out := make([]SecurityFinding, 0, len(s.findings))
	for _, f := range s.findings {
		out = append(out, *f)
	}
	return out
}

// GetLastReport returns the most recent security scan report, if any.
func (s *SecurityMonitorWatchdog) GetLastReport() *SecurityReport {
	s.mu.RLock()
	defer s.mu.RUnlock()
	if s.lastReport == nil {
		return nil
	}
	cp := *s.lastReport
	return &cp
}

// AuditSecurity scans the environment for security vulnerabilities and threats.
func (s *SecurityMonitorWatchdog) AuditSecurity() (*SecurityReport, error) {
	s.mu.Lock()
	if s.status == StatusFailed {
		reason := s.failureReason
		s.mu.Unlock()
		return nil, fmt.Errorf("security monitor is in failed state (%s)", reason)
	}
	hook := s.scanHook
	s.mu.Unlock()

	var hookReport *SecurityReport
	if hook != nil {
		rep, err := hook()
		if err != nil {
			return nil, err
		}
		hookReport = rep
	}

	s.mu.Lock()
	defer s.mu.Unlock()

	s.securityScans++
	missed := append([]string{}, s.missedVulnerabilities...)

	if hookReport != nil {
		for _, f := range hookReport.Findings {
			existing, exists := s.findings[f.ID]
			if !exists || existing.Status != "remediated" {
				cp := f
				if cp.Status == "" {
					cp.Status = "open"
				}
				if cp.DetectedAt.IsZero() {
					cp.DetectedAt = time.Now()
				}
				s.findings[cp.ID] = &cp
			}
		}
	}

	openFindings := make([]SecurityFinding, 0)
	for _, f := range s.findings {
		if f.Status == "open" || f.Status == "remediating" {
			openFindings = append(openFindings, *f)
		}
	}

	vaultOK := true
	var anomalies []string
	if hookReport != nil {
		vaultOK = hookReport.VaultIntegrityOk
		anomalies = append([]string{}, hookReport.NetworkAnomalies...)
	}

	report := &SecurityReport{
		ScanTime:              time.Now(),
		VulnerabilitiesFound:  len(missed) + len(openFindings),
		MissedVulnerabilities: missed,
		Findings:              openFindings,
		VaultIntegrityOk:      vaultOK,
		NetworkAnomalies:      anomalies,
		Healthy:               len(missed) == 0 && len(openFindings) == 0 && vaultOK,
	}
	s.lastReport = report
	return report, nil
}

// ReportMissedVulnerability records a vulnerability missed by the Security Agent,
// triggering Queen's "Missed Vulnerability OR Vulnerability in Security Agent?" oversight branch.
func (s *SecurityMonitorWatchdog) ReportMissedVulnerability(description string) {
	s.mu.Lock()
	s.missedVulnerabilities = append(s.missedVulnerabilities, description)
	if s.status == StatusHealthy {
		s.status = StatusDegraded
		s.failureReason = fmt.Sprintf("Missed vulnerability detected: %s", description)
	}
	cb := s.onIncident
	s.mu.Unlock()

	if cb != nil {
		cb(Incident{
			ID:          fmt.Sprintf("inc-sec-missed-%d", time.Now().UnixNano()),
			Severity:    "CRITICAL",
			Escalation:  EscalationLevelQueenSecurityTakeover,
			Target:      RoleSecurityMonitor,
			Description: fmt.Sprintf("Queen Oversight detected missed vulnerability in Security Agent: %s", description),
			DetectedBy:  RoleQueen,
			Timestamp:   time.Now(),
			Resolved:    false,
		})
	}
}

// GetMissedVulnerabilities returns a copy of currently unresolved missed vulnerabilities.
func (s *SecurityMonitorWatchdog) GetMissedVulnerabilities() []string {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return append([]string{}, s.missedVulnerabilities...)
}

// HasOversightIssue checks core.png's condition:
// "Queen Oversight: Missed Vulnerability OR Vulnerability in Security Agent?"
func (s *SecurityMonitorWatchdog) HasOversightIssue() (bool, string) {
	s.mu.RLock()
	defer s.mu.RUnlock()

	if s.status != StatusHealthy {
		return true, fmt.Sprintf("Security Agent status=%s (%s)", s.status, s.failureReason)
	}
	if len(s.missedVulnerabilities) > 0 {
		return true, fmt.Sprintf("Security Agent missed vulnerabilities: %s", strings.Join(s.missedVulnerabilities, "; "))
	}
	return false, ""
}

// CheckAndHealHiveMonitor provides peer watchdog healing for Hive Monitor (defense-in-depth).
func (s *SecurityMonitorWatchdog) CheckAndHealHiveMonitor() (bool, error) {
	s.mu.Lock()
	if s.status == StatusFailed {
		reason := s.failureReason
		s.mu.Unlock()
		return false, fmt.Errorf("security monitor cannot heal hive monitor: security monitor itself is failed (%s)", reason)
	}

	if s.hiveMonitor == nil {
		s.mu.Unlock()
		return false, fmt.Errorf("no hive monitor registered to inspect")
	}

	hiveStatus, failureReason := s.hiveMonitor.GetStatus()
	if hiveStatus == StatusHealthy {
		s.mu.Unlock()
		return false, nil
	}

	s.remediationsCount++
	cb := s.onIncident
	hive := s.hiveMonitor
	s.mu.Unlock()

	if cb != nil {
		cb(Incident{
			ID:          fmt.Sprintf("inc-sec-heal-%d", time.Now().UnixNano()),
			Severity:    "CRITICAL",
			Escalation:  EscalationLevelSecurityFixHive,
			Target:      RoleHiveMonitor,
			Description: fmt.Sprintf("Hive Monitor issue detected (%s). Security Monitor initiating peer auto-remediation.", failureReason),
			DetectedBy:  RoleSecurityMonitor,
			Timestamp:   time.Now(),
			Resolved:    false,
		})
	}

	if err := hive.Recover(RoleSecurityMonitor); err != nil {
		return false, fmt.Errorf("security monitor failed to remediate hive monitor: %w", err)
	}

	return true, nil
}

// GetStatus returns the health status of Security Monitor.
func (s *SecurityMonitorWatchdog) GetStatus() (HealthStatus, string) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.status, s.failureReason
}

// GetHeartbeat generates a heartbeat struct for Queen.
func (s *SecurityMonitorWatchdog) GetHeartbeat() Heartbeat {
	s.mu.RLock()
	defer s.mu.RUnlock()

	return Heartbeat{
		Sender:    RoleSecurityMonitor,
		Timestamp: time.Now(),
		Status:    s.status,
		Details:   s.failureReason,
		Metrics: map[string]interface{}{
			"remediations_count":     s.remediationsCount,
			"security_scans":         s.securityScans,
			"missed_vulnerabilities": len(s.missedVulnerabilities),
		},
	}
}

// SimulateIssue causes the Security Monitor to fail (e.g. vulnerability or crash).
func (s *SecurityMonitorWatchdog) SimulateIssue(reason string) {
	s.mu.Lock()
	s.status = StatusFailed
	s.failureReason = reason
	cb := s.onIncident
	s.mu.Unlock()

	if cb != nil {
		cb(Incident{
			ID:          fmt.Sprintf("inc-sec-%d", time.Now().UnixNano()),
			Severity:    "CRITICAL",
			Escalation:  EscalationLevelQueenSecurityTakeover,
			Target:      RoleSecurityMonitor,
			Description: fmt.Sprintf("Security Monitor malfunction/vulnerability: %s", reason),
			DetectedBy:  RoleSecurityMonitor,
			Timestamp:   time.Now(),
			Resolved:    false,
		})
	}
}

// Recover restores the Security Monitor to healthy operation and clears resolved missed vulnerabilities.
func (s *SecurityMonitorWatchdog) Recover(healedBy AgentRole) error {
	s.mu.Lock()
	prevReason := s.failureReason
	s.status = StatusHealthy
	s.failureReason = ""
	s.missedVulnerabilities = make([]string, 0)
	cb := s.onIncident
	s.mu.Unlock()

	if cb != nil {
		cb(Incident{
			ID:          fmt.Sprintf("inc-heal-sec-%d", time.Now().UnixNano()),
			Severity:    "INFO",
			Escalation:  EscalationLevelNone,
			Target:      RoleSecurityMonitor,
			Description: fmt.Sprintf("Security Monitor successfully restored by %s (Previous error: %s)", healedBy, prevReason),
			DetectedBy:  healedBy,
			ResolvedBy:  healedBy,
			Timestamp:   time.Now(),
			Resolved:    true,
			Resolution:  "Security policies reloaded, missed vulnerabilities remediated, and threat daemon active.",
		})
	}
	return nil
}
