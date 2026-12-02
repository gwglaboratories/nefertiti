package services

import (
	"github.com/a2aproject/a2a-go/v2/a2a"
)

// GetSkills returns the list of skills offered by the research agent.
func GetSkills() []a2a.AgentSkill {
	return []a2a.AgentSkill{
		{
			ID:          "research",
			Name:        "Research",
			Description: "Performs deep academic and technical research using web and specialized databases.",
			Tags:        []string{"research", "search"},
		},
		{
			ID:          "synthesis",
			Name:        "Synthesis",
			Description: "Analyzes gathered research data to generate structured insights and reports.",
			Tags:        []string{"analysis", "synthesis"},
		},
	}
}
