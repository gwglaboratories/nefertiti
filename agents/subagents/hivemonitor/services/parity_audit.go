package services

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
	"time"

	"gopkg.in/yaml.v3"
)

var (
	paritySlugRe = regexp.MustCompile(`^[a-z0-9][a-z0-9_-]{0,47}$`)

	parityReservedSlugs = map[string]bool{
		"default":         true,
		"hermes":          true,
		"test":            true,
		"tmp":             true,
		"root":            true,
		"sudo":            true,
		"routa":           true,
		"backlog-refiner": true,
		"crafter":         true,
		"developer":       true,
		"gate":            true,
		"issue-refiner":   true,
	}

	parityAllowedRoles = map[string]bool{
		"DEVELOPER": true,
		"CRAFTER":   true,
		"GATE":      true,
		"ROUTA":     true,
	}

	parityForbiddenToolsets = map[string]bool{
		"computer_use": true,
	}
)

// ParityAuditor implements Andor's System Integrity audit verifying 1-to-1 parity
// between Routa Hive specialists and paired Hermes profiles, plus gating autonomous expansions.
type ParityAuditor struct {
	RoutaSpecialistsDir string
	HermesHome          string
	RoutaAPIURL         string
	HermesBaseURL       string
	HermesAPIKey        string
	HTTPClient          *http.Client
}

// ParityAuditReport summarizes live Routa specialist <-> Hermes profile consistency.
type ParityAuditReport struct {
	Passed                 bool     `json:"passed"`
	HiveSpecialists        []string `json:"hive_specialists"`
	HermesProfiles         []string `json:"hermes_profiles"`
	PairedCount            int      `json:"paired_count"`
	MissingHermesProfiles  []string `json:"missing_hermes_profiles"`
	OrphanedHermesProfiles []string `json:"orphaned_hermes_profiles"`
	PolicyViolations       []string `json:"policy_violations"`
	LiveRoutaReachable     bool     `json:"live_routa_reachable"`
	LiveHermesReachable    bool     `json:"live_hermes_reachable"`
	CheckedAt              string   `json:"checked_at"`
}

// ExpansionValidationRequest is sent by Coder Crew before activating a new specialist+profile pair.
type ExpansionValidationRequest struct {
	Slug           string `json:"slug"`
	SpecialistPath string `json:"specialist_path"`
	ProfileDir     string `json:"profile_dir"`
}

// ExpansionValidationResult is the Hive Integrity Monitor gate verdict.
type ExpansionValidationResult struct {
	Approved  bool     `json:"approved"`
	Slug      string   `json:"slug"`
	Issues    []string `json:"issues,omitempty"`
	CheckedAt string   `json:"checked_at"`
}

// NewDefaultParityAuditor resolves default filesystem paths and optional live API endpoints.
func NewDefaultParityAuditor() *ParityAuditor {
	specDir := strings.TrimSpace(os.Getenv("ROUTA_SPECIALISTS_RESOURCE_DIR"))
	if specDir == "" {
		for _, c := range []string{
			"/home/mtagab/nefertiti_latest/routa-engine/resources/specialists",
			"/opt/nefertiti/routa-engine/resources/specialists",
		} {
			if fi, err := os.Stat(c); err == nil && fi.IsDir() {
				specDir = c
				break
			}
		}
		if specDir == "" {
			specDir = "/home/mtagab/nefertiti_latest/routa-engine/resources/specialists"
		}
	}

	hermesHome := strings.TrimSpace(os.Getenv("HERMES_HOME"))
	if hermesHome == "" {
		hermesHome = "/opt/nefertiti/hermes"
	}

	routaAPI := strings.TrimRight(strings.TrimSpace(os.Getenv("ROUTA_API_URL")), "/")
	if routaAPI == "" {
		routaAPI = "http://127.0.0.1:3210"
	}

	hermesBase := strings.TrimRight(strings.TrimSpace(os.Getenv("HERMES_BASE_URL")), "/")
	if hermesBase == "" {
		hermesBase = "http://127.0.0.1:8642"
	}

	apiKey := strings.TrimSpace(os.Getenv("HERMES_API_KEY"))
	if apiKey == "" {
		apiKey = strings.TrimSpace(os.Getenv("API_SERVER_KEY"))
	}
	if apiKey == "" {
		apiKey = readEnvValueFromFile(filepath.Join(hermesHome, ".env"), "API_SERVER_KEY", "HERMES_API_KEY")
	}

	return &ParityAuditor{
		RoutaSpecialistsDir: specDir,
		HermesHome:          hermesHome,
		RoutaAPIURL:         routaAPI,
		HermesBaseURL:       hermesBase,
		HermesAPIKey:        apiKey,
		HTTPClient:          &http.Client{Timeout: 4 * time.Second},
	}
}

func readEnvValueFromFile(path string, keys ...string) string {
	raw, err := os.ReadFile(path)
	if err != nil {
		return ""
	}
	for _, line := range strings.Split(string(raw), "\n") {
		s := strings.TrimSpace(line)
		if s == "" || strings.HasPrefix(s, "#") {
			continue
		}
		parts := strings.SplitN(s, "=", 2)
		if len(parts) != 2 {
			continue
		}
		k := strings.TrimSpace(parts[0])
		v := strings.Trim(strings.TrimSpace(parts[1]), `"'`)
		for _, want := range keys {
			if k == want && v != "" {
				return v
			}
		}
	}
	return ""
}

type specialistYAMLDoc struct {
	ID           string                 `yaml:"id"`
	Name         string                 `yaml:"name"`
	Description  string                 `yaml:"description"`
	Role         string                 `yaml:"role"`
	SystemPrompt string                 `yaml:"system_prompt"`
	RoleReminder string                 `yaml:"role_reminder"`
	Metadata     map[string]interface{} `yaml:"metadata"`
}

type hermesProfileConfigDoc struct {
	Toolsets         []string               `yaml:"toolsets"`
	PlatformToolsets map[string][]string    `yaml:"platform_toolsets"`
	HiveProfile      map[string]interface{} `yaml:"hive_profile"`
}

func (a *ParityAuditor) inspectPair(slug, specPath, profileDir string) []string {
	var issues []string

	if !paritySlugRe.MatchString(slug) || parityReservedSlugs[slug] {
		issues = append(issues, fmt.Sprintf("invalid or reserved specialist/profile slug %q", slug))
		return issues
	}

	// 1. Validate Routa specialist YAML
	rawSpec, err := os.ReadFile(specPath)
	if err != nil {
		issues = append(issues, fmt.Sprintf("missing Routa specialist YAML at %s: %v", specPath, err))
	} else {
		var sdoc specialistYAMLDoc
		if err := yaml.Unmarshal(rawSpec, &sdoc); err != nil {
			issues = append(issues, fmt.Sprintf("invalid Routa specialist YAML for %s: %v", slug, err))
		} else {
			if strings.TrimSpace(sdoc.ID) != slug {
				issues = append(issues, fmt.Sprintf("specialist YAML id %q does not match slug %q", sdoc.ID, slug))
			}
			if strings.TrimSpace(sdoc.Name) == "" {
				issues = append(issues, fmt.Sprintf("specialist %q missing name", slug))
			}
			if !parityAllowedRoles[strings.ToUpper(strings.TrimSpace(sdoc.Role))] {
				issues = append(issues, fmt.Sprintf("specialist %q has invalid role %q", slug, sdoc.Role))
			}
			if strings.TrimSpace(sdoc.SystemPrompt) == "" {
				issues = append(issues, fmt.Sprintf("specialist %q missing system_prompt", slug))
			}
			hp, _ := sdoc.Metadata["hermes_profile"].(string)
			if strings.TrimSpace(hp) != slug {
				issues = append(issues, fmt.Sprintf("specialist %q metadata.hermes_profile=%q must match %q", slug, hp, slug))
			}
		}
	}

	// 2. Validate paired Hermes profile
	cfgPath := filepath.Join(profileDir, "config.yaml")
	soulPath := filepath.Join(profileDir, "SOUL.md")
	metaPath := filepath.Join(profileDir, "profile.yaml")

	rawCfg, err := os.ReadFile(cfgPath)
	if err != nil {
		issues = append(issues, fmt.Sprintf("missing Hermes profile config.yaml for %s: %v", slug, err))
	} else {
		var cdoc hermesProfileConfigDoc
		if err := yaml.Unmarshal(rawCfg, &cdoc); err != nil {
			issues = append(issues, fmt.Sprintf("invalid Hermes profile config.yaml for %s: %v", slug, err))
		} else {
			sid, _ := cdoc.HiveProfile["specialist_id"].(string)
			if strings.TrimSpace(sid) != slug {
				issues = append(issues, fmt.Sprintf("Hermes profile %q hive_profile.specialist_id=%q must match %q", slug, sid, slug))
			}
			allTS := append([]string{}, cdoc.Toolsets...)
			if cdoc.PlatformToolsets != nil {
				allTS = append(allTS, cdoc.PlatformToolsets["api_server"]...)
			}
			for _, ts := range allTS {
				if parityForbiddenToolsets[strings.ToLower(strings.TrimSpace(ts))] {
					issues = append(issues, fmt.Sprintf("Hermes profile %q enables disallowed toolset %q", slug, ts))
				}
			}
		}
	}

	rawSoul, err := os.ReadFile(soulPath)
	if err != nil || strings.TrimSpace(string(rawSoul)) == "" {
		issues = append(issues, fmt.Sprintf("Hermes profile %q missing non-empty SOUL.md", slug))
	}
	if _, err := os.Stat(metaPath); err != nil {
		issues = append(issues, fmt.Sprintf("Hermes profile %q missing profile.yaml", slug))
	}

	return issues
}

// ValidateExpansion checks a newly scaffolded specialist+profile pair before activation.
func (a *ParityAuditor) ValidateExpansion(req ExpansionValidationRequest) ExpansionValidationResult {
	slug := strings.ToLower(strings.TrimSpace(req.Slug))
	specPath := strings.TrimSpace(req.SpecialistPath)
	if specPath == "" {
		specPath = filepath.Join(a.RoutaSpecialistsDir, "hive", slug+".yaml")
	}
	profDir := strings.TrimSpace(req.ProfileDir)
	if profDir == "" {
		profDir = filepath.Join(a.HermesHome, "profiles", slug)
	}

	// Enforce path confinement under the configured roots
	absSpecRoot, _ := filepath.Abs(a.RoutaSpecialistsDir)
	absSpecPath, _ := filepath.Abs(specPath)
	absProfRoot, _ := filepath.Abs(filepath.Join(a.HermesHome, "profiles"))
	absProfDir, _ := filepath.Abs(profDir)

	var issues []string
	if !strings.HasPrefix(absSpecPath, absSpecRoot+string(os.PathSeparator)) {
		issues = append(issues, "specialist_path escapes configured Routa specialists root")
	}
	if !strings.HasPrefix(absProfDir, absProfRoot+string(os.PathSeparator)) {
		issues = append(issues, "profile_dir escapes configured Hermes profiles root")
	}
	if len(issues) == 0 {
		issues = a.inspectPair(slug, specPath, profDir)
	}

	return ExpansionValidationResult{
		Approved:  len(issues) == 0,
		Slug:      slug,
		Issues:    issues,
		CheckedAt: time.Now().UTC().Format(time.RFC3339),
	}
}

// AuditParity scans Routa Hive specialists and Hermes profiles (disk + live APIs) to verify 1-to-1 parity.
func (a *ParityAuditor) AuditParity(ctx context.Context) ParityAuditReport {
	report := ParityAuditReport{
		HiveSpecialists:        []string{},
		HermesProfiles:         []string{},
		MissingHermesProfiles:  []string{},
		OrphanedHermesProfiles: []string{},
		PolicyViolations:       []string{},
		CheckedAt:              time.Now().UTC().Format(time.RFC3339),
	}

	hiveSpecSet := make(map[string]string)
	hiveDir := filepath.Join(a.RoutaSpecialistsDir, "hive")
	if entries, err := os.ReadDir(hiveDir); err == nil {
		for _, e := range entries {
			if e.IsDir() || !strings.HasSuffix(e.Name(), ".yaml") {
				continue
			}
			slug := strings.TrimSuffix(e.Name(), ".yaml")
			hiveSpecSet[slug] = filepath.Join(hiveDir, e.Name())
		}
	}

	profSet := make(map[string]string)
	profRoot := filepath.Join(a.HermesHome, "profiles")
	if entries, err := os.ReadDir(profRoot); err == nil {
		for _, e := range entries {
			if !e.IsDir() || strings.HasPrefix(e.Name(), ".") {
				continue
			}
			profSet[e.Name()] = filepath.Join(profRoot, e.Name())
		}
	}

	for s := range hiveSpecSet {
		report.HiveSpecialists = append(report.HiveSpecialists, s)
	}
	sort.Strings(report.HiveSpecialists)

	for p := range profSet {
		report.HermesProfiles = append(report.HermesProfiles, p)
	}
	sort.Strings(report.HermesProfiles)

	for _, s := range report.HiveSpecialists {
		profDir, ok := profSet[s]
		if !ok {
			report.MissingHermesProfiles = append(report.MissingHermesProfiles, s)
			continue
		}
		report.PairedCount++
		pairIssues := a.inspectPair(s, hiveSpecSet[s], profDir)
		report.PolicyViolations = append(report.PolicyViolations, pairIssues...)
	}

	for _, p := range report.HermesProfiles {
		if _, ok := hiveSpecSet[p]; !ok {
			report.OrphanedHermesProfiles = append(report.OrphanedHermesProfiles, p)
		}
	}

	// Best-effort live API reachability verification
	if a.HTTPClient != nil && a.RoutaAPIURL != "" {
		if req, err := http.NewRequestWithContext(ctx, http.MethodGet, a.RoutaAPIURL+"/api/specialists", nil); err == nil {
			if resp, err := a.HTTPClient.Do(req); err == nil {
				if resp.StatusCode == http.StatusOK {
					report.LiveRoutaReachable = true
				}
				resp.Body.Close()
			}
		}
	}
	if a.HTTPClient != nil && a.HermesBaseURL != "" {
		if req, err := http.NewRequestWithContext(ctx, http.MethodGet, a.HermesBaseURL+"/v1/profiles", nil); err == nil {
			if a.HermesAPIKey != "" {
				req.Header.Set("Authorization", "Bearer "+a.HermesAPIKey)
			}
			if resp, err := a.HTTPClient.Do(req); err == nil {
				if resp.StatusCode == http.StatusOK {
					var parsed struct {
						Data []map[string]interface{} `json:"data"`
					}
					if json.NewDecoder(resp.Body).Decode(&parsed) == nil {
						report.LiveHermesReachable = true
					}
				}
				resp.Body.Close()
			}
		}
	}

	report.Passed = len(report.HiveSpecialists) > 0 &&
		len(report.MissingHermesProfiles) == 0 &&
		len(report.OrphanedHermesProfiles) == 0 &&
		len(report.PolicyViolations) == 0
	return report
}
