package models

import "time"

// Message represents a persisted conversation message.
type Message struct {
	ContextID string
	TaskID    string
	Role      string
	Content   string
	CreatedOn time.Time
}

type Config struct {
	Coordinator struct {
		Address       string `yaml:"address"`
		StartupPolicy string `yaml:"startup_policy"`
		Subagents     struct {
			Infrastructure string `yaml:"infrastructure"`
			Research       string `yaml:"research"`
			Security       string `yaml:"security"`
			CoderCrew      string `yaml:"coder_crew"`
			HiveMonitor    string `yaml:"hive_monitor"`
		} `yaml:"subagents"`
	} `yaml:"coordinator"`
	Authenticator string `yaml:"authenticator"`

	Server struct {
		Addr     string `yaml:"addr"`
		CertFile string `yaml:"cert_file"`
		KeyFile  string `yaml:"key_file"`
		CAFile   string `yaml:"ca_file"`
	} `yaml:"server"`

	LLM LLMConfig `yaml:"llm"`
}

type LLMConfig struct {
	Mode  string `yaml:"mode"`
	Model string `yaml:"model"`
	Local struct {
		URL string `yaml:"url"`
	} `yaml:"local"`
	Cloud struct {
		URL    string `yaml:"url"`
		APIKey string `yaml:"api_key"`
	} `yaml:"cloud"`
	OpenRouter struct {
		URL           string `yaml:"url"`
		APIKey        string `yaml:"api_key"`
		Model         string `yaml:"model"`
		FallbackURL   string `yaml:"fallback_url"`
		FallbackModel string `yaml:"fallback_model"`
	} `yaml:"openrouter"`
}
