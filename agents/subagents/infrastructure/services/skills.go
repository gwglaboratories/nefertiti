package services

import (
	"github.com/a2aproject/a2a-go/v2/a2a"
)

// GetSkills returns the list of skills offered by the infrastructure agent.
func GetSkills() []a2a.AgentSkill {
	return []a2a.AgentSkill{
		{
			ID:          "resource_optimization",
			Name:        "Resource Optimization",
			Description: "Analyzes system workload and recommends infrastructure scaling or cost-saving measures.",
			Tags:        []string{"infrastructure", "scaling", "optimization"},
		},
		{
			ID:          "architecture_review",
			Name:        "Architecture Review",
			Description: "Evaluates system design against cloud-native best practices for reliability and scalability.",
			Tags:        []string{"infrastructure", "architecture", "cloud-native"},
		},
	}
}
