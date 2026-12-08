package main

import (
	"os"

	"gopkg.in/yaml.v3"
)

type Config struct {
	Authenticator string `yaml:"authenticator"`
	Server struct {
		Addr     string `yaml:"addr"`
		CertFile string `yaml:"cert_file"`
		KeyFile  string `yaml:"key_file"`
		CAFile   string `yaml:"ca_file"`
	} `yaml:"server"`
}

func loadConfig() *Config {
	cfg := &Config{}
	cfg.Server.Addr = ":8183"
	cfg.Server.CertFile = "certs/coordinator.crt"
	cfg.Server.KeyFile = "certs/coordinator.key"
	cfg.Server.CAFile = "certs/ca.crt"

	data, err := os.ReadFile("config.yaml")
	if err == nil {
		yaml.Unmarshal(data, cfg)
	}

	if cfg.Authenticator != "" {
		cfg.Server.Addr = cfg.Authenticator
	}
	return cfg
}
