package services

import (
	"github.com/a2aproject/a2a-go/v2/a2a"
)

// GetSkills returns the list of skills offered by the Hive Integrity Monitor.
func GetSkills() []a2a.AgentSkill {
	return []a2a.AgentSkill{
		{
			ID:          "process_audit",
			Name:        "Process & Queen Integrity Audit",
			Description: "Continuously audits active tasks, agent processes, and Queen (Coordinator) integrity in the hive.",
			Tags:        []string{"integrity", "processes", "queen", "audit", "monitoring"},
		},
		{
			ID:          "task_isolation",
			Name:        "Fault & Anomaly Isolation",
			Description: "Isolates failing or stalled components to prevent cascading hive deadlock.",
			Tags:        []string{"fault_tolerance", "isolation", "recovery"},
		},
		{
			ID:          "heartbeat_vitality",
			Name:        "Heartbeat Vitality Check",
			Description: "Provides real-time health telemetry and heartbeat reporting to peer Security and Queen watchdogs.",
			Tags:        []string{"heartbeat", "vitality", "redundancy"},
		},
	}
}
