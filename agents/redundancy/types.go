package redundancy

import (
	"strings"
	"time"
)

// AgentRole defines the role of an agent in the redundancy mesh.
type AgentRole string

const (
	RoleHiveMonitor     AgentRole = "hive_monitor"
	RoleSecurityMonitor AgentRole = "security_monitor"
	RoleQueen           AgentRole = "queen_of_the_hive"
	RoleDevAgent        AgentRole = "development_agent"
)

// AgentCategory classifies a failed agent per core.png's "Identify Failed Agent" branch.
type AgentCategory string

const (
	CategoryStandardAgent    AgentCategory = "standard_agent"
	CategoryDevelopmentAgent AgentCategory = "development_agent"
)

// TriggerSource identifies whether a task originated from a Tier 3 user request or a Security trigger.
type TriggerSource string

const (
	TriggerTier3Request  TriggerSource = "tier3_request"
	TriggerSecurityAlert TriggerSource = "security_trigger"
)

// HealthStatus defines the health of a monitor or agent.
type HealthStatus string

const (
	StatusHealthy    HealthStatus = "healthy"
	StatusDegraded   HealthStatus = "degraded"
	StatusFailed     HealthStatus = "failed"
	StatusTakingOver HealthStatus = "taking_over"
)

// EscalationLevel defines the current fault/remediation level in the system.
type EscalationLevel string

const (
	EscalationLevelNone                  EscalationLevel = "NORMAL"
	EscalationLevelHivePaused            EscalationLevel = "HIVE_PAUSED"
	EscalationLevelSecurityFixHive       EscalationLevel = "SECURITY_HEALING_HIVE"
	EscalationLevelQueenHiveTakeover     EscalationLevel = "QUEEN_HIVE_INTEGRITY_TAKEOVER"
	EscalationLevelQueenSecurityTakeover EscalationLevel = "QUEEN_SECURITY_TAKEOVER"
	EscalationLevelQueenTakeover         EscalationLevel = "QUEEN_EMERGENCY_TAKEOVER"
	EscalationLevelDevAgentFix           EscalationLevel = "DELEGATE_FIX_TO_DEV_AGENT"
	EscalationLevelQueenDevFix           EscalationLevel = "QUEEN_RESOLVES_DEV_ERROR"
	EscalationLevelOperatorRequired      EscalationLevel = "OPERATOR_ESCALATION_REQUIRED"
)

// Heartbeat represents a periodic vitality message from a monitor.
type Heartbeat struct {
	Sender    AgentRole              `json:"sender"`
	Timestamp time.Time              `json:"timestamp"`
	Status    HealthStatus           `json:"status"`
	Details   string                 `json:"details,omitempty"`
	Metrics   map[string]interface{} `json:"metrics,omitempty"`
}

// MonitoredProcess represents a process or agent task tracked by Hive Monitor.
type MonitoredProcess struct {
	ID              string                 `json:"id"`
	Name            string                 `json:"name"`
	TargetAgent     string                 `json:"target_agent"`
	TriggerSource   TriggerSource          `json:"trigger_source,omitempty"`
	Status          string                 `json:"status"` // running, completed, error, isolated, resolved
	StartedAt       time.Time              `json:"started_at"`
	LastHeartbeat   time.Time              `json:"last_heartbeat"`
	StallTimeoutSec int                    `json:"stall_timeout_sec,omitempty"`
	MaxDurationSec  int                    `json:"max_duration_sec,omitempty"`
	Metadata        map[string]interface{} `json:"metadata,omitempty"`
	ErrorMessage    string                 `json:"error_message,omitempty"`
}

// AuditResult represents the evaluation of a monitored process.
type AuditResult struct {
	ProcessID   string    `json:"process_id"`
	TargetAgent string    `json:"target_agent,omitempty"`
	Passed      bool      `json:"passed"`
	RequiresFix bool      `json:"requires_fix"`
	Reason      string    `json:"reason,omitempty"`
	Timestamp   time.Time `json:"timestamp"`
}

// HivePauseState captures the global "Pause Hive Activity Immediately" gate state.
type HivePauseState struct {
	Paused          bool          `json:"paused"`
	Reason          string        `json:"reason,omitempty"`
	TriggeredBy     AgentRole     `json:"triggered_by,omitempty"`
	FailedAgent     string        `json:"failed_agent,omitempty"`
	FailedCategory  AgentCategory `json:"failed_category,omitempty"`
	RemediationPath string        `json:"remediation_path,omitempty"` // delegate_fix_to_dev_agent | delegate_fix_to_queen
	PausedAt        time.Time     `json:"paused_at,omitempty"`
	ResumedAt       time.Time     `json:"resumed_at,omitempty"`
}

// RemediationRecord captures the Identify Failed Agent -> Fix -> Re-Audit flow per core.png.
type RemediationRecord struct {
	ID              string        `json:"id"`
	FailedAgent     string        `json:"failed_agent"`
	Category        AgentCategory `json:"category"`
	Reason          string        `json:"reason"`
	RemediationPath string        `json:"remediation_path"`
	HandledBy       AgentRole     `json:"handled_by"`
	DevProcessRan   bool          `json:"dev_process_ran"`
	ReAudited       bool          `json:"re_audited"`
	Success         bool          `json:"success"`
	AttemptCount    int           `json:"attempt_count,omitempty"`
	CircuitBroken   bool          `json:"circuit_broken,omitempty"`
	Summary         string        `json:"summary"`
	Timestamp       time.Time     `json:"timestamp"`
}

// Incident tracks an anomaly, remediation action, or escalation event.
type Incident struct {
	ID          string          `json:"id"`
	Severity    string          `json:"severity"` // INFO, WARNING, CRITICAL, EMERGENCY
	Escalation  EscalationLevel `json:"escalation"`
	Target      AgentRole       `json:"target"`
	Description string          `json:"description"`
	DetectedBy  AgentRole       `json:"detected_by"`
	ResolvedBy  AgentRole       `json:"resolved_by,omitempty"`
	Timestamp   time.Time       `json:"timestamp"`
	Resolved    bool            `json:"resolved"`
	Resolution  string          `json:"resolution,omitempty"`
}

// SecurityFinding represents a detected vulnerability or security posture issue.
type SecurityFinding struct {
	ID                string    `json:"id"`
	Severity          string    `json:"severity"` // LOW, MEDIUM, HIGH, CRITICAL
	Category          string    `json:"category"` // tls, permissions, mesh, service, cve
	Title             string    `json:"title"`
	Description       string    `json:"description"`
	Target            string    `json:"target,omitempty"`
	Status            string    `json:"status"` // open, remediating, remediated
	DetectedAt        time.Time `json:"detected_at"`
	RemediationTaskID string    `json:"remediation_task_id,omitempty"`
	RemediationReport string    `json:"remediation_report,omitempty"`
	RemediatedAt      time.Time `json:"remediated_at,omitempty"`
}

// SecurityReport represents a vulnerability or posture scan result.
type SecurityReport struct {
	ScanTime              time.Time         `json:"scan_time"`
	VulnerabilitiesFound  int               `json:"vulnerabilities_found"`
	MissedVulnerabilities []string          `json:"missed_vulnerabilities,omitempty"`
	Findings              []SecurityFinding `json:"findings,omitempty"`
	VaultIntegrityOk      bool              `json:"vault_integrity_ok"`
	NetworkAnomalies      []string          `json:"network_anomalies,omitempty"`
	Healthy               bool              `json:"healthy"`
}

// TakeoverReport details the actions executed by the Queen during an oversight takeover.
type TakeoverReport struct {
	TakeoverID            string             `json:"takeover_id"`
	Timestamp             time.Time          `json:"timestamp"`
	TriggerReason         string             `json:"trigger_reason"`
	Escalation            EscalationLevel    `json:"escalation"`
	HivePaused            bool               `json:"hive_paused"`
	HiveMonitorHealed     bool               `json:"hive_monitor_healed"`
	SecurityMonitorHealed bool               `json:"security_monitor_healed"`
	ProcessesStabilized   int                `json:"processes_stabilized"`
	SecurityRestored      bool               `json:"security_restored"`
	Remediation           *RemediationRecord `json:"remediation,omitempty"`
	Logs                  []string           `json:"logs"`
}

// ClassifyAgent categorizes an agent name into Standard Agent vs. Development Agent per core.png.
func ClassifyAgent(agentName string) AgentCategory {
	switch strings.ToLower(strings.TrimSpace(agentName)) {
	case "coder", "coder_crew", "coder-crew", "codercrew", "development_agent", "dev_agent", "dev":
		return CategoryDevelopmentAgent
	default:
		return CategoryStandardAgent
	}
}
