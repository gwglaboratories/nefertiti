package main

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"syscall"
	"time"

	"gopkg.in/yaml.v3"
)

var (
	expansionSlugRe = regexp.MustCompile(`^[a-z0-9][a-z0-9_-]{0,47}$`)

	reservedExpansionSlugs = map[string]bool{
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

	canonicalProtectedSlugs = map[string]bool{
		"mustapha":  true,
		"jacques":   true,
		"nefertiti": true,
		"andor":     true,
		"cleo":      true,
	}

	validSpecialistRoles = map[string]bool{
		"DEVELOPER": true,
		"CRAFTER":   true,
		"GATE":      true,
		"ROUTA":     true,
	}

	forbiddenAutonomousToolsets = map[string]bool{
		"computer_use": true,
	}
)

// SpecialistExpansionRequest describes a new paired Routa specialist + Hermes profile
// to be autonomously scaffolded and validated by Hive Integrity Monitor (Andor).
type SpecialistExpansionRequest struct {
	Slug            string   `json:"slug"`
	Name            string   `json:"name,omitempty"`
	SpecialistTitle string   `json:"specialist_title,omitempty"`
	Role            string   `json:"role,omitempty"`
	Description     string   `json:"description,omitempty"`
	Flow            string   `json:"flow,omitempty"`
	SystemPrompt    string   `json:"system_prompt,omitempty"`
	RoleReminder    string   `json:"role_reminder,omitempty"`
	Model           string   `json:"model,omitempty"`
	Provider        string   `json:"provider,omitempty"`
	BaseURL         string   `json:"base_url,omitempty"`
	Toolsets        []string `json:"toolsets,omitempty"`
	SkillSlug       string   `json:"skill_slug,omitempty"`
	Prompt          string   `json:"prompt,omitempty"`
}

// SpecialistExpansionResult reports the created artifacts and Hive Integrity validation outcome.
type SpecialistExpansionResult struct {
	Approved          bool     `json:"approved"`
	RolledBack        bool     `json:"rolled_back,omitempty"`
	Slug              string   `json:"slug"`
	Name              string   `json:"name"`
	SpecialistPath    string   `json:"specialist_path"`
	HermesProfileDir  string   `json:"hermes_profile_dir"`
	HermesConfigPath  string   `json:"hermes_config_path"`
	HermesSoulPath    string   `json:"hermes_soul_path"`
	ValidationIssues  []string `json:"validation_issues,omitempty"`
	Error             string   `json:"error,omitempty"`
}

// ExpansionPaths configures filesystem targets and optional Hive Integrity validation endpoint.
type ExpansionPaths struct {
	RoutaSpecialistsDir string
	HermesHome          string
	HiveMonitorURL      string
	HTTPClient          *http.Client
	SkipIntegrityGate   bool
}

func resolveExpansionPaths(hiveAddr string, client *http.Client) ExpansionPaths {
	specDir := strings.TrimSpace(os.Getenv("ROUTA_SPECIALISTS_RESOURCE_DIR"))
	if specDir == "" {
		candidates := []string{
			"/home/mtagab/nefertiti_latest/routa-engine/resources/specialists",
			"/opt/nefertiti/routa-engine/resources/specialists",
		}
		for _, c := range candidates {
			if fi, err := os.Stat(c); err == nil && fi.IsDir() {
				specDir = c
				break
			}
		}
		if specDir == "" {
			specDir = candidates[0]
		}
	}

	hermesHome := strings.TrimSpace(os.Getenv("HERMES_HOME"))
	if hermesHome == "" {
		hermesHome = "/opt/nefertiti/hermes"
	}

	return ExpansionPaths{
		RoutaSpecialistsDir: specDir,
		HermesHome:          hermesHome,
		HiveMonitorURL:      strings.TrimRight(strings.TrimSpace(hiveAddr), "/"),
		HTTPClient:          client,
	}
}

func normalizeExpansionSlug(raw string) (string, error) {
	s := strings.ToLower(strings.TrimSpace(raw))
	for _, prefix := range []string{"specialist:", "profile:", "agent:", "skill:", "tool:"} {
		if strings.HasPrefix(s, prefix) {
			s = strings.TrimPrefix(s, prefix)
		}
	}
	// Reject path traversal, path separators, or control chars outright rather than silently sanitizing them
	if strings.Contains(s, "..") || strings.ContainsAny(s, "/\\\x00") {
		return "", fmt.Errorf("invalid specialist/profile slug %q: path separators and traversal sequences are forbidden", raw)
	}
	if !expansionSlugRe.MatchString(s) {
		return "", fmt.Errorf("invalid specialist/profile slug %q (must match [a-z0-9][a-z0-9_-]{0,47})", raw)
	}
	if reservedExpansionSlugs[s] {
		return "", fmt.Errorf("specialist/profile slug %q is reserved", s)
	}
	if canonicalProtectedSlugs[s] {
		return "", fmt.Errorf("specialist/profile slug %q is a protected canonical Hive agent and cannot be overwritten via autonomous expansion", s)
	}
	return s, nil
}

func inheritParentOwnership(targetPath, referenceDir string) {
	if os.Geteuid() != 0 {
		return
	}
	fi, err := os.Stat(referenceDir)
	if err != nil {
		return
	}
	st, ok := fi.Sys().(*syscall.Stat_t)
	if !ok {
		return
	}
	_ = filepath.Walk(targetPath, func(p string, _ os.FileInfo, walkErr error) error {
		if walkErr == nil {
			_ = os.Chown(p, int(st.Uid), int(st.Gid))
		}
		return nil
	})
}

func titleCaseSlug(slug string) string {
	parts := strings.FieldsFunc(slug, func(r rune) bool { return r == '-' || r == '_' })
	for i, p := range parts {
		if len(p) > 0 {
			parts[i] = strings.ToUpper(p[:1]) + p[1:]
		}
	}
	if len(parts) == 0 {
		return slug
	}
	return strings.Join(parts, " ")
}

func writeFileAtomic(path string, data []byte, perm os.FileMode) error {
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return err
	}
	tmp := fmt.Sprintf("%s.tmp.%d", path, time.Now().UnixNano())
	if err := os.WriteFile(tmp, data, perm); err != nil {
		return err
	}
	if err := os.Rename(tmp, path); err != nil {
		_ = os.Remove(tmp)
		return err
	}
	return nil
}

func sanitizeToolsets(raw []string) ([]string, error) {
	out := make([]string, 0, len(raw))
	seen := make(map[string]bool)
	for _, ts := range raw {
		t := strings.ToLower(strings.TrimSpace(ts))
		if t == "" || seen[t] {
			continue
		}
		if forbiddenAutonomousToolsets[t] {
			return nil, fmt.Errorf("toolset %q is disallowed for autonomous profile creation", t)
		}
		seen[t] = true
		out = append(out, t)
	}
	return out, nil
}

// ExpandHiveSpecialistAndProfile atomically creates a paired Routa specialist YAML and
// Hermes profile, validates both through Hive Integrity Monitor (/expansion/validate),
// and rolls back both artifacts if validation fails.
func ExpandHiveSpecialistAndProfile(
	ctx context.Context,
	req SpecialistExpansionRequest,
	paths ExpansionPaths,
) SpecialistExpansionResult {
	res := SpecialistExpansionResult{}

	slug, err := normalizeExpansionSlug(req.Slug)
	if err != nil {
		res.Error = err.Error()
		return res
	}
	res.Slug = slug

	toolsets, err := sanitizeToolsets(req.Toolsets)
	if err != nil {
		res.Error = err.Error()
		return res
	}

	name := strings.TrimSpace(req.Name)
	if name == "" {
		name = titleCaseSlug(slug)
	}
	res.Name = name

	specTitle := strings.TrimSpace(req.SpecialistTitle)
	if specTitle == "" {
		specTitle = name + " Specialist"
	}

	role := strings.ToUpper(strings.TrimSpace(req.Role))
	if !validSpecialistRoles[role] {
		role = "DEVELOPER"
	}

	flow := strings.TrimSpace(req.Flow)
	if flow == "" {
		flow = slug
	}

	desc := strings.TrimSpace(req.Description)
	if desc == "" {
		if strings.TrimSpace(req.Prompt) != "" {
			desc = fmt.Sprintf("%s — autonomous Hive specialist created for: %s", specTitle, strings.TrimSpace(req.Prompt))
		} else {
			desc = fmt.Sprintf("%s — autonomous Hive specialist paired with Hermes profile '%s'.", specTitle, slug)
		}
	}
	if len(desc) > 280 {
		desc = desc[:280]
	}

	sysPrompt := strings.TrimSpace(req.SystemPrompt)
	if sysPrompt == "" {
		sysPrompt = fmt.Sprintf(
			"You are %s (%s) of the Nefertiti Hive.\n"+
				"Execute atomic Kanban cards within your domain cleanly, verify deliverables against acceptance criteria, "+
				"and report concrete evidence without exposing secrets or internal paths.",
			name, specTitle,
		)
	}

	roleReminder := strings.TrimSpace(req.RoleReminder)
	if roleReminder == "" {
		roleReminder = fmt.Sprintf("You are %s (%s). Stay within atomic card scope and verify outputs with concrete evidence.", name, specTitle)
	}

	modelName := strings.TrimSpace(req.Model)
	if modelName == "" {
		modelName = "openai/gpt-oss-safeguard-20b"
	}
	providerName := strings.TrimSpace(req.Provider)
	if providerName == "" {
		providerName = "openrouter"
	}
	baseURL := strings.TrimSpace(req.BaseURL)
	if baseURL == "" {
		baseURL = "https://openrouter.ai/api/v1"
	}

	specPath := filepath.Join(paths.RoutaSpecialistsDir, "hive", slug+".yaml")
	profileDir := filepath.Join(paths.HermesHome, "profiles", slug)
	cfgPath := filepath.Join(profileDir, "config.yaml")
	soulPath := filepath.Join(profileDir, "SOUL.md")
	profileMetaPath := filepath.Join(profileDir, "profile.yaml")

	res.SpecialistPath = specPath
	res.HermesProfileDir = profileDir
	res.HermesConfigPath = cfgPath
	res.HermesSoulPath = soulPath

	// Refuse to overwrite already-existing specialist YAML or Hermes profile directory
	_, specExisted := os.Stat(specPath)
	_, profExisted := os.Stat(profileDir)
	if specExisted == nil || profExisted == nil {
		res.Error = fmt.Sprintf("specialist/profile %q already exists and cannot be overwritten via /dev/expand", slug)
		return res
	}

	rollback := func(reason string, issues []string) SpecialistExpansionResult {
		if specExisted != nil {
			_ = os.Remove(specPath)
		}
		if profExisted != nil {
			_ = os.RemoveAll(profileDir)
		}
		res.Approved = false
		res.RolledBack = true
		res.ValidationIssues = issues
		res.Error = reason
		return res
	}

	// 1. Write Routa specialist YAML
	specDoc := map[string]interface{}{
		"id":            slug,
		"name":          name,
		"description":   desc,
		"role":          role,
		"model_tier":    "SMART",
		"system_prompt": sysPrompt,
		"role_reminder": roleReminder,
		"metadata": map[string]interface{}{
			"agent_name":       name,
			"specialist_title": specTitle,
			"hermes_profile":   slug,
			"flow":             flow,
			"tools_assigned":   len(toolsets) > 0,
			"created_by":       "andor-autonomous-expansion",
			"skill_slug":       strings.TrimSpace(req.SkillSlug),
		},
	}
	specBytes, err := yaml.Marshal(specDoc)
	if err != nil {
		res.Error = fmt.Sprintf("marshal specialist yaml failed: %v", err)
		return res
	}
	if err := writeFileAtomic(specPath, specBytes, 0o644); err != nil {
		res.Error = fmt.Sprintf("write specialist yaml failed: %v", err)
		return res
	}

	// 2. Scaffold paired Hermes profile directory (matching `hermes profile create --no-skills`)
	for _, sub := range []string{"memories", "sessions", "skills", "skins", "logs", "plans", "workspace", "cron", "home"} {
		if err := os.MkdirAll(filepath.Join(profileDir, sub), 0o755); err != nil {
			return rollback(fmt.Sprintf("create profile subdir %s failed: %v", sub, err), nil)
		}
	}
	_ = writeFileAtomic(
		filepath.Join(profileDir, ".no-bundled-skills"),
		[]byte("Created with autonomous Hive expansion (no bundled skill seeding).\n"),
		0o644,
	)

	profileMetaBytes, _ := yaml.Marshal(map[string]interface{}{
		"description": desc,
	})
	if err := writeFileAtomic(profileMetaPath, profileMetaBytes, 0o644); err != nil {
		return rollback(fmt.Sprintf("write profile.yaml failed: %v", err), nil)
	}

	hermesCfgDoc := map[string]interface{}{
		"model": map[string]interface{}{
			"default":  modelName,
			"provider": providerName,
			"base_url": baseURL,
		},
		"toolsets": toolsets,
		"platform_toolsets": map[string]interface{}{
			"api_server": toolsets,
		},
		"hive_profile": map[string]interface{}{
			"specialist_id":    slug,
			"agent_name":       name,
			"specialist_title": specTitle,
			"flow":             flow,
			"tools_assigned":   len(toolsets) > 0,
			"created_by":       "andor-autonomous-expansion",
		},
	}
	hermesCfgBytes, err := yaml.Marshal(hermesCfgDoc)
	if err != nil {
		return rollback(fmt.Sprintf("marshal hermes config.yaml failed: %v", err), nil)
	}
	if err := writeFileAtomic(cfgPath, hermesCfgBytes, 0o644); err != nil {
		return rollback(fmt.Sprintf("write hermes config.yaml failed: %v", err), nil)
	}

	soulContent := fmt.Sprintf(
		"# %s — %s\n\nYou are **%s**, the %s of the Nefertiti Hive.\n\n## Role & Responsibilities\n- %s\n- Stay within assigned atomic Kanban card acceptance criteria and report concrete verification evidence.\n",
		name, specTitle, name, specTitle, desc,
	)
	if err := writeFileAtomic(soulPath, []byte(soulContent), 0o644); err != nil {
		return rollback(fmt.Sprintf("write hermes SOUL.md failed: %v", err), nil)
	}

	// Ensure created artifacts inherit the non-root owner of the target directories when running as root
	inheritParentOwnership(specPath, paths.RoutaSpecialistsDir)
	inheritParentOwnership(profileDir, paths.HermesHome)

	// 3. Hive Integrity Monitor validation gate (/expansion/validate)
	if !paths.SkipIntegrityGate && paths.HiveMonitorURL != "" && paths.HTTPClient != nil {
		valPayload, _ := json.Marshal(map[string]interface{}{
			"slug":            slug,
			"specialist_path": specPath,
			"profile_dir":     profileDir,
		})
		httpReq, reqErr := http.NewRequestWithContext(
			ctx,
			http.MethodPost,
			paths.HiveMonitorURL+"/expansion/validate",
			bytes.NewReader(valPayload),
		)
		if reqErr != nil {
			return rollback(fmt.Sprintf("build integrity validation request failed: %v", reqErr), nil)
		}
		httpReq.Header.Set("Content-Type", "application/json")
		resp, doErr := paths.HTTPClient.Do(httpReq)
		if doErr != nil {
			return rollback(fmt.Sprintf("hive integrity monitor validation unreachable: %v", doErr), nil)
		}
		body, _ := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
		resp.Body.Close()

		var parsed struct {
			Approved bool     `json:"approved"`
			Issues   []string `json:"issues"`
			Error    string   `json:"error"`
		}
		_ = json.Unmarshal(body, &parsed)
		if resp.StatusCode >= 300 || !parsed.Approved {
			reason := parsed.Error
			if reason == "" {
				reason = fmt.Sprintf("hive integrity monitor rejected expansion (HTTP %d)", resp.StatusCode)
			}
			return rollback(reason, parsed.Issues)
		}
	}

	res.Approved = true
	return res
}
