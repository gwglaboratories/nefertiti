package services

import "github.com/a2aproject/a2a-go/v2/a2a"

func GetSkills() []a2a.AgentSkill {
	return []a2a.AgentSkill{
		{
			ID:          "code_generation",
			Name:        "Code Generation",
			Description: "Generates high-quality source code based on user requirements.",
			Tags:        []string{"coding", "development", "software"},
		},
		{
			ID:          "file_packaging",
			Name:        "File Packaging",
			Description: "Automatically identifies and packages generated code into downloadable ZIP archives.",
			Tags:        []string{"packaging", "zip", "files"},
		},
		{
			ID:          "refactoring",
			Name:        "Refactoring",
			Description: "Analyzes and improves existing code structures.",
			Tags:        []string{"refactoring", "optimization"},
		},
	}
}
