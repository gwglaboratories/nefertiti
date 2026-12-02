package services

import (
	"github.com/a2aproject/a2a-go/v2/a2a"
)

// GetSkills returns the list of skills offered by the security agent.
func GetSkills() []a2a.AgentSkill {
	return []a2a.AgentSkill{
		{
			ID:          "threat_analysis",
			Name:        "Threat Analysis",
			Description: "Analyzes system logs and network patterns to identify potential security threats.",
			Tags:        []string{"security", "threats", "analysis"},
		},
		{
			ID:          "vulnerability_assessment",
			Name:        "Vulnerability Assessment",
			Description: "Provides expert reports on security vulnerabilities and hardening recommendations.",
			Tags:        []string{"security", "vulnerability", "hardening"},
		},
	}
}
