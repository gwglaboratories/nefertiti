package main

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"time"

	"agents/subagents/coder-crew/services"
)

// skillCodeGenerator generates Python tool code from chat messages (implemented via Ollama/OpenRouter or mocked in tests).
type skillCodeGenerator func(ctx context.Context, messages []services.Message) (string, error)

func newOllamaSkillGenerator(client *services.OllamaClient, model string) skillCodeGenerator {
	if client == nil {
		return nil
	}
	return func(ctx context.Context, messages []services.Message) (string, error) {
		resCh, errCh := client.StreamChat(model, messages)
		var sb strings.Builder
		for {
			select {
			case <-ctx.Done():
				// Drain remaining channel messages asynchronously so StreamChat goroutine cannot block.
				go func() {
					for range resCh {
					}
					for range errCh {
					}
				}()
				return "", ctx.Err()
			case chunk, ok := <-resCh:
				if !ok {
					if err := <-errCh; err != nil {
						return "", err
					}
					return sb.String(), nil
				}
				sb.WriteString(chunk)
			}
		}
	}
}

func devCreateMaxRepairTurns() int {
	raw := strings.TrimSpace(os.Getenv("CODER_DEV_CREATE_MAX_REPAIR_TURNS"))
	if raw == "" {
		return 1
	}
	n, err := strconv.Atoi(raw)
	if err != nil {
		return 1
	}
	if n < 0 {
		return 0
	}
	if n > 3 {
		return 3
	}
	return n
}

var (
	fencedCodeBlockRe = regexp.MustCompile("(?is)```(?:python|py)?\\s*\\n([\\s\\S]*?)```")

	staticForbiddenPatterns = []struct {
		name string
		re   *regexp.Regexp
	}{
		{"forbidden_import_subprocess", regexp.MustCompile(`\b(?:import\s+subprocess|from\s+subprocess\s+import)\b`)},
		{"forbidden_import_os", regexp.MustCompile(`\b(?:import\s+os\b|from\s+os\s+import)\b`)},
		{"forbidden_import_shutil", regexp.MustCompile(`\b(?:import\s+shutil|from\s+shutil\s+import)\b`)},
		{"forbidden_import_ctypes", regexp.MustCompile(`\b(?:import\s+ctypes|from\s+ctypes\s+import)\b`)},
		{"forbidden_import_socket", regexp.MustCompile(`\b(?:import\s+socket|from\s+socket\s+import)\b`)},
		{"forbidden_import_network", regexp.MustCompile(`\b(?:urllib\.request|http\.client|import\s+requests\b|from\s+requests\b|import\s+httpx\b|from\s+httpx\b|import\s+ftplib\b|import\s+smtplib\b|import\s+paramiko\b|import\s+telnetlib\b|import\s+webbrowser\b|import\s+xmlrpc\b)`)},
		{"forbidden_import_dynamic", regexp.MustCompile(`\b(?:import\s+importlib|from\s+importlib\s+import|import\s+runpy|from\s+runpy\s+import|import\s+pty|import\s+pickle|import\s+marshal|import\s+shelve|import\s+multiprocessing|import\s+signal)\b`)},
		{"forbidden_call_eval_exec", regexp.MustCompile(`\b(?:eval|exec|compile|__import__|breakpoint)\s*\(`)},
		{"forbidden_call_open", regexp.MustCompile(`\bopen\s*\(`)},
		{"forbidden_dunder_escape", regexp.MustCompile(`__(?:subclasses|globals|builtins|mro|bases|code|class)__`)},
	}
)

// extractPythonCode extracts the Python source code from a markdown-fenced or raw LLM response.
func extractPythonCode(raw string) string {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" {
		return ""
	}
	matches := fencedCodeBlockRe.FindAllStringSubmatch(trimmed, -1)
	if len(matches) > 0 {
		best := ""
		for _, m := range matches {
			if len(m) < 2 {
				continue
			}
			candidate := strings.TrimSpace(m[1])
			if strings.Contains(candidate, "def run") && strings.Contains(candidate, "def self_test") {
				return candidate
			}
			if len(candidate) > len(best) {
				best = candidate
			}
		}
		if best != "" {
			return best
		}
	}
	// Strip stray markdown fences if unclosed
	trimmed = strings.TrimPrefix(trimmed, "```python")
	trimmed = strings.TrimPrefix(trimmed, "```py")
	trimmed = strings.TrimPrefix(trimmed, "```")
	trimmed = strings.TrimSuffix(trimmed, "```")
	return strings.TrimSpace(trimmed)
}

// validateGeneratedPythonStatic performs a fast regex pre-filter before invoking the Python AST verifier.
func validateGeneratedPythonStatic(code string) []string {
	violations := make([]string, 0)
	if strings.TrimSpace(code) == "" {
		return []string{"empty generated Python source"}
	}
	for _, rule := range staticForbiddenPatterns {
		if rule.re.MatchString(code) {
			violations = append(violations, rule.name)
		}
	}
	return violations
}

const pythonASTSafetyCheckerScript = `
import ast
import json
import sys

FORBIDDEN_ROOT_MODULES = {
    "os", "posix", "nt", "subprocess", "shutil", "ctypes", "cffi", "socket",
    "ssl", "http", "ftplib", "smtplib", "imaplib", "poplib", "telnetlib",
    "paramiko", "requests", "httpx", "aiohttp", "webbrowser", "xmlrpc",
    "pty", "tty", "termios", "fcntl", "resource", "signal", "multiprocessing",
    "concurrent", "importlib", "runpy", "pickle", "marshal", "shelve",
    "pathlib", "tempfile", "glob", "sqlite3", "dbm", "builtins", "inspect",
    "gc", "code", "codeop", "pdb", "bdb", "venv", "ensurepip", "pip",
    "site", "sysconfig", "platform", "getpass", "pwd", "grp", "spwd",
}

FORBIDDEN_DOTTED_MODULES = {
    "urllib.request", "urllib.error", "urllib.robotparser",
}

FORBIDDEN_CALLS = {
    "eval", "exec", "compile", "__import__", "open", "breakpoint", "input",
    "globals", "locals", "vars", "getattr", "setattr", "delattr",
}

FORBIDDEN_SYS_ATTRS = {
    "modules", "meta_path", "path_hooks", "path_importer_cache",
    "settrace", "setprofile", "addaudithook", "audit", "excepthook",
}

ALLOWED_DUNDER_ATTRS = {
    "__name__", "__doc__", "__init__", "__str__", "__repr__", "__len__",
}

path = sys.argv[1]
with open(path, "r", encoding="utf-8") as fh:
    src = fh.read()

violations = []
try:
    tree = ast.parse(src, filename=path)
except SyntaxError as exc:
    print(json.dumps({"safe": False, "violations": [f"syntax_error: line {exc.lineno}: {exc.msg}"]}))
    sys.exit(0)

top_level_funcs = {
    node.name for node in tree.body if isinstance(node, ast.FunctionDef)
}
if "run" not in top_level_funcs:
    violations.append("missing_required_function:run")
if "self_test" not in top_level_funcs:
    violations.append("missing_required_function:self_test")

for node in ast.walk(tree):
    if isinstance(node, ast.Import):
        for alias in node.names:
            name = (alias.name or "").strip()
            root = name.split(".", 1)[0]
            if root in FORBIDDEN_ROOT_MODULES or name in FORBIDDEN_DOTTED_MODULES:
                violations.append(f"forbidden_import:{name}")
            elif root == "urllib" and name != "urllib.parse":
                violations.append(f"forbidden_import:{name}")
    elif isinstance(node, ast.ImportFrom):
        mod = (node.module or "").strip()
        root = mod.split(".", 1)[0] if mod else ""
        if root in FORBIDDEN_ROOT_MODULES or mod in FORBIDDEN_DOTTED_MODULES:
            violations.append(f"forbidden_import_from:{mod}")
        elif root == "urllib":
            if mod == "urllib":
                for alias in node.names:
                    if alias.name != "parse":
                        violations.append(f"forbidden_import_from:urllib.{alias.name}")
            elif mod != "urllib.parse":
                violations.append(f"forbidden_import_from:{mod}")
    elif isinstance(node, ast.Call):
        if isinstance(node.func, ast.Name) and node.func.id in FORBIDDEN_CALLS:
            violations.append(f"forbidden_call:{node.func.id}")
        elif isinstance(node.func, ast.Attribute) and node.func.attr in FORBIDDEN_CALLS:
            violations.append(f"forbidden_method_call:{node.func.attr}")
    elif isinstance(node, ast.Attribute):
        attr = node.attr
        if attr.startswith("__") and attr.endswith("__") and attr not in ALLOWED_DUNDER_ATTRS:
            violations.append(f"forbidden_dunder_attr:{attr}")
        if isinstance(node.value, ast.Name) and node.value.id == "sys" and attr in FORBIDDEN_SYS_ATTRS:
            violations.append(f"forbidden_sys_attr:sys.{attr}")

# Deduplicate preserving order
seen = set()
deduped = []
for v in violations:
    if v not in seen:
        seen.add(v)
        deduped.append(v)

print(json.dumps({"safe": len(deduped) == 0, "violations": deduped}))
`

func runPythonASTSafetyCheck(ctx context.Context, pyPath string) ([]string, error) {
	checkCtx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()

	cmd := exec.CommandContext(checkCtx, "python3", "-I", "-c", pythonASTSafetyCheckerScript, pyPath)
	cmd.Env = []string{"PATH=/usr/bin:/bin", "PYTHONDONTWRITEBYTECODE=1"}
	out, err := cmd.CombinedOutput()
	if err != nil {
		return []string{fmt.Sprintf("ast_checker_error: %v (%s)", err, strings.TrimSpace(string(out)))}, err
	}

	var parsed struct {
		Safe       bool     `json:"safe"`
		Violations []string `json:"violations"`
	}
	if jErr := json.Unmarshal(bytes.TrimSpace(out), &parsed); jErr != nil {
		return []string{fmt.Sprintf("ast_checker_parse_error: %v (%s)", jErr, strings.TrimSpace(string(out)))}, jErr
	}
	if !parsed.Safe {
		return parsed.Violations, nil
	}
	return nil, nil
}

func buildSkillGenerationMessages(spec, slug, taskPrompt string) []services.Message {
	systemPrompt := `You are the Nefertiti Coder Crew Development Agent building a verified Python 3 capability tool (` + "`tool.py`" + `) for Hermes.

STRICT REQUIREMENTS:
1. Return ONLY a single complete Python 3 module inside a fenced ` + "```python" + ` code block. No extra prose.
2. Implement REAL, functional capability logic tailored to the requested capability and task goal — DO NOT write a static echo stub.
3. Define top-level functions:
   - ` + "`def run(payload: dict) -> dict:`" + ` returning a JSON-serializable dict containing at least ` + "`\"status\": \"ok\"`" + `, ` + "`\"capability\"`" + `, ` + "`\"slug\"`" + `, and meaningful computed/transformed output fields for the capability.
   - ` + "`def self_test() -> bool:`" + ` exercising ` + "`run(...)`" + ` with realistic AND discriminating edge-case inputs (e.g., duplicate keys if first-record-wins applies, boundary values, equal/tie inputs, arithmetic checks) and asserting exact expected output values so that a broken copy of ` + "`run(...)`" + ` (e.g., flipping first-record-wins to last-record-wins or flipping an operator) MUST fail an assertion, returning ` + "`True`" + `.
4. Include ` + "`if __name__ == \"__main__\":`" + ` handling:
   - ` + "`--self-test`" + `: call ` + "`self_test()`" + `, print JSON ` + "`{\"self_test\": true, \"slug\": \"...\"}`" + `, exit 0 on success or 1 on failure.
   - Otherwise: read optional JSON from stdin (or default to ` + "`{}`" + `) and print ` + "`json.dumps(run(payload))`" + `.
5. SAFETY & SANDBOX RULES (strictly enforced by static AST filter before execution):
   - Use ONLY pure Python 3 standard library modules for data/logic (e.g., ` + "`json`, `sys`, `re`, `math`, `csv`, `io`, `datetime`, `collections`, `itertools`, `statistics`, `hashlib`, `base64`, `hmac`, `html`, `xml.etree.ElementTree`, `urllib.parse`, `decimal`, `string`, `textwrap`, `calendar`, `uuid`, `typing`, `zlib`" + `).
   - NEVER import ` + "`os`, `subprocess`, `shutil`, `ctypes`, `socket`, `http`, `urllib.request`, `requests`, `httpx`, `pathlib`, `tempfile`, `importlib`, `runpy`, `pickle`, `marshal`, `sqlite3`, `signal`, `multiprocessing`, `pty`" + `.
   - NEVER call ` + "`eval`, `exec`, `compile`, `__import__`, `open`, `input`, `breakpoint`, `getattr`, `setattr`, `delattr`, `globals`, `locals`, `vars`" + `.
   - NEVER access dunder escape attributes like ` + "`__subclasses__`, `__globals__`, `__builtins__`, `__class__`" + `.`

	userPrompt := fmt.Sprintf(
		"Build a real, self-contained Python 3 tool.py for:\n- Capability: %s\n- Skill slug: %s\n- Task context: %s\n\nEnsure `run(payload)` performs genuine computation/parsing/formatting/validation for this capability, and `self_test()` thoroughly verifies that real behavior.",
		spec,
		slug,
		strings.TrimSpace(taskPrompt),
	)

	return []services.Message{
		{Role: "system", Content: systemPrompt},
		{Role: "user", Content: userPrompt},
	}
}

func buildAndTestSkillWithGenerator(
	ctx context.Context,
	skillsRoot, spec, slug, taskPrompt string,
	maxRepairTurns int,
	gen skillCodeGenerator,
) (string, string, map[string]interface{}, bool) {
	unlock := lockSkillSlug(slug)
	defer unlock()

	if gen == nil {
		return "", "", map[string]interface{}{
			"capability": spec,
			"slug":       slug,
			"test":       "llm_generate",
			"passed":     false,
			"error":      "no LLM skill generator configured",
		}, false
	}

	if maxRepairTurns < 0 {
		maxRepairTurns = 0
	}
	if maxRepairTurns > 3 {
		maxRepairTurns = 3
	}
	maxAttempts := 1 + maxRepairTurns

	if err := os.MkdirAll(skillsRoot, 0755); err != nil {
		return "", "", map[string]interface{}{
			"capability": spec,
			"slug":       slug,
			"test":       "scaffold_root",
			"passed":     false,
			"error":      err.Error(),
		}, false
	}

	stageDir, err := os.MkdirTemp(skillsRoot, ".stage-"+slug+"-*")
	if err != nil {
		return "", "", map[string]interface{}{
			"capability": spec,
			"slug":       slug,
			"test":       "stage_dir",
			"passed":     false,
			"error":      err.Error(),
		}, false
	}
	defer os.RemoveAll(stageDir)

	skillDir := filepath.Join(skillsRoot, slug)
	finalSkillMdPath := filepath.Join(skillDir, "SKILL.md")
	finalHelperPyPath := filepath.Join(skillDir, "tool.py")
	stagedSkillMdPath := filepath.Join(stageDir, "SKILL.md")
	stagedHelperPyPath := filepath.Join(stageDir, "tool.py")

	messages := buildSkillGenerationMessages(spec, slug, taskPrompt)
	sanitizedEnv := []string{"PATH=/usr/bin:/bin", "PYTHONDONTWRITEBYTECODE=1"}

	var (
		lastViolations     []string
		lastCompileOut     string
		lastTestOut        string
		lastErr            string
		lastMutationReport *MutationVerificationReport
		attempts           int
		safetyPassed       bool
	)

	for attempt := 1; attempt <= maxAttempts; attempt++ {
		attempts = attempt
		safetyPassed = false
		lastViolations = nil
		lastCompileOut = ""
		lastTestOut = ""
		lastErr = ""

		genCtx, cancelGen := context.WithTimeout(ctx, 45*time.Second)
		rawResp, genErr := gen(genCtx, messages)
		cancelGen()
		if genErr != nil {
			lastErr = fmt.Sprintf("llm generation failed on attempt %d: %v", attempt, genErr)
			if attempt < maxAttempts {
				messages = append(messages, services.Message{
					Role:    "user",
					Content: "Previous generation call failed. Please output only a clean, valid Python 3 module in a ```python block implementing run(payload) and self_test().",
				})
			}
			continue
		}

		helperPy := extractPythonCode(rawResp)
		if helperPy == "" {
			lastErr = fmt.Sprintf("attempt %d returned empty Python code", attempt)
			if attempt < maxAttempts {
				messages = append(messages,
					services.Message{Role: "assistant", Content: rawResp},
					services.Message{Role: "user", Content: "Your response did not contain valid Python code. Output ONLY a complete Python 3 module inside a ```python fenced code block defining run(payload) and self_test()."},
				)
			}
			continue
		}

		// Layer 1 static safety filter (regex) BEFORE writing or executing anything
		staticViolations := validateGeneratedPythonStatic(helperPy)
		if len(staticViolations) > 0 {
			lastViolations = staticViolations
			lastErr = fmt.Sprintf("static safety filter rejected generated code: %s", strings.Join(staticViolations, ", "))
			if attempt < maxAttempts {
				messages = append(messages,
					services.Message{Role: "assistant", Content: "```python\n" + helperPy + "\n```"},
					services.Message{
						Role: "user",
						Content: fmt.Sprintf(
							"Your generated tool.py was REJECTED by the static safety filter with violations: %s. "+
								"Rewrite the complete Python 3 module using ONLY safe pure-stdlib modules (no os, subprocess, open, socket, urllib.request, eval/exec, or dunder escapes). Output ONLY a ```python block.",
							strings.Join(staticViolations, ", "),
						),
					},
				)
			}
			continue
		}

		if err := os.WriteFile(stagedHelperPyPath, []byte(helperPy+"\n"), 0755); err != nil {
			lastErr = err.Error()
			break
		}

		// Layer 2 static safety filter (Python AST check — does NOT execute the candidate file)
		astViolations, astErr := runPythonASTSafetyCheck(ctx, stagedHelperPyPath)
		if astErr != nil || len(astViolations) > 0 {
			lastViolations = astViolations
			lastErr = fmt.Sprintf("AST safety filter rejected generated code: %s", strings.Join(astViolations, ", "))
			if attempt < maxAttempts {
				messages = append(messages,
					services.Message{Role: "assistant", Content: "```python\n" + helperPy + "\n```"},
					services.Message{
						Role: "user",
						Content: fmt.Sprintf(
							"Your generated tool.py failed static AST safety/structure verification: %s. "+
								"Fix all syntax, missing required function (run, self_test), or forbidden import/call issues and return the complete fixed module in a ```python block.",
							strings.Join(astViolations, ", "),
						),
					},
				)
			}
			continue
		}
		safetyPassed = true

		// Automated compile + self-test verification in isolated staging dir with bounded timeout & sanitized env
		compileCtx, cancelCompile := context.WithTimeout(ctx, 15*time.Second)
		compileCmd := exec.CommandContext(compileCtx, "python3", "-I", "-m", "py_compile", stagedHelperPyPath)
		compileCmd.Dir = stageDir
		compileCmd.Env = sanitizedEnv
		compileOut, compileErr := compileCmd.CombinedOutput()
		cancelCompile()
		lastCompileOut = strings.TrimSpace(string(compileOut))
		if compileErr != nil {
			lastErr = fmt.Sprintf("py_compile failed: %v (%s)", compileErr, lastCompileOut)
			if attempt < maxAttempts {
				messages = append(messages,
					services.Message{Role: "assistant", Content: "```python\n" + helperPy + "\n```"},
					services.Message{
						Role: "user",
						Content: fmt.Sprintf(
							"Your generated tool.py failed `py_compile` with error:\n%s\n\nFix the syntax/compilation issue and return the complete corrected Python 3 module in a ```python block.",
							lastErr,
						),
					},
				)
			}
			continue
		}

		// Run --self-test on original code AND deliberately broken AST copies with full runner telemetry
		mutReport, mutErr := runSkillMutationVerification(ctx, stageDir, stagedHelperPyPath, sanitizedEnv, 4)
		if mutErr != nil {
			lastErr = fmt.Sprintf("self_test mutation verifier failed: %v", mutErr)
			if attempt < maxAttempts {
				messages = append(messages,
					services.Message{Role: "assistant", Content: "```python\n" + helperPy + "\n```"},
					services.Message{
						Role: "user",
						Content: fmt.Sprintf(
							"Your generated tool.py failed test/mutation verification:\n%s\n\nFix the issue while respecting all safety constraints and return the complete corrected Python 3 module in a ```python block.",
							lastErr,
						),
					},
				)
			}
			continue
		}
		lastMutationReport = &mutReport
		lastTestOut = strings.TrimSpace(mutReport.OriginalRun.Stdout)
		if mutReport.OriginalRun.Stderr != "" {
			if lastTestOut != "" {
				lastTestOut += "\n"
			}
			lastTestOut += mutReport.OriginalRun.Stderr
		}

		if mutReport.OriginalRun.ExitCode != 0 {
			lastErr = fmt.Sprintf(
				"self_test failed (exit_code=%d, runtime=%dms, command=%s): %s",
				mutReport.OriginalRun.ExitCode,
				mutReport.OriginalRun.RuntimeMs,
				mutReport.OriginalRun.Command,
				lastTestOut,
			)
			if attempt < maxAttempts {
				messages = append(messages,
					services.Message{Role: "assistant", Content: "```python\n" + helperPy + "\n```"},
					services.Message{
						Role: "user",
						Content: fmt.Sprintf(
							"Your generated tool.py failed `--self-test` with error:\n%s\n\nFix the runtime/assertion failure while respecting all safety constraints and return the complete corrected Python 3 module in a ```python block.",
							lastErr,
						),
					},
				)
			}
			continue
		}

		// Reject weak/tautological self_test() suites that fail to catch ANY deliberately broken copy
		if mutReport.MutantsTested > 0 && mutReport.MutantsKilled == 0 {
			var missed []string
			for _, mr := range mutReport.Results {
				if !mr.Detected {
					missed = append(missed, mr.Explanation)
				}
			}
			lastErr = fmt.Sprintf(
				"mutation verification failed (killed 0/%d deliberately broken copies): %s",
				mutReport.MutantsTested,
				strings.Join(missed, " | "),
			)
			if attempt < maxAttempts {
				messages = append(messages,
					services.Message{Role: "assistant", Content: "```python\n" + helperPy + "\n```"},
					services.Message{
						Role: "user",
						Content: fmt.Sprintf(
							"Your `self_test()` passed on the original code, BUT it FAILED to detect any deliberately broken copy of `run()`:\n%s\n\nStrengthen `self_test()` with discriminating test inputs and concrete assertions (e.g., duplicate keys to verify first-record-wins, boundary values, exact computed fields) so broken copies fail assertions. Output ONLY a ```python block.",
							strings.Join(missed, "\n"),
						),
					},
				)
			}
			continue
		}

		// All checks passed! Write SKILL.md and atomically promote into final skill directory.
		contextSnippet := strings.TrimSpace(taskPrompt)
		if len(contextSnippet) > 200 {
			contextSnippet = contextSnippet[:200] + "..."
		}
		if contextSnippet == "" {
			contextSnippet = spec
		}

		skillMd := fmt.Sprintf(`---
name: %s
category: auto-generated
generated_by: coder-crew-llm
safety_verified: true
mutation_verified: true
mutants_killed: %d
mutants_tested: %d
attempts: %d
description: LLM-built, safety- and mutation-verified capability created by Coder Crew for '%s'.
---

# %s

Dynamically built and verified via Nefertiti Coder Crew Development Process to satisfy capability `+"`%s`"+`.

## Task Context

%s

## Verification Telemetry

- Runner command: `+"`%s`"+`
- Exit code: %d | Runtime: %dms | Assertions: %d
- Differential mutation verification: %s

## Usage

Run `+"`python3 %s --self-test`"+` to verify the helper module, or invoke `+"`run(payload)`"+` from Python (or pipe JSON stdin to `+"`python3 %s`"+`).
`, slug, mutReport.MutantsKilled, mutReport.MutantsTested, attempt, spec, slug, spec, contextSnippet,
			mutReport.OriginalRun.Command, mutReport.OriginalRun.ExitCode, mutReport.OriginalRun.RuntimeMs, mutReport.OriginalRun.AssertionsCount,
			mutReport.Summary, finalHelperPyPath, finalHelperPyPath)

		if err := os.WriteFile(stagedSkillMdPath, []byte(skillMd), 0644); err != nil {
			return "", "", map[string]interface{}{
				"capability":    spec,
				"slug":          slug,
				"test":          "write_skill_md",
				"passed":        false,
				"attempts":      attempts,
				"safety_passed": safetyPassed,
				"error":         err.Error(),
			}, false
		}

		result := map[string]interface{}{
			"capability":            spec,
			"slug":                  slug,
			"test":                  "llm_generate+safety_filter+py_compile+self_test+mutation_verify",
			"passed":                true,
			"attempts":              attempts,
			"repaired":              attempts > 1,
			"safety_passed":         true,
			"compile_output":        lastCompileOut,
			"test_output":           lastTestOut,
			"test_telemetry":        mutReport.OriginalRun,
			"mutation_verification": mutReport,
		}

		if err := os.MkdirAll(skillDir, 0755); err != nil {
			result["passed"] = false
			result["error"] = err.Error()
			return "", "", result, false
		}
		if err := os.Rename(stagedSkillMdPath, finalSkillMdPath); err != nil {
			result["passed"] = false
			result["error"] = err.Error()
			return "", "", result, false
		}
		if err := os.Rename(stagedHelperPyPath, finalHelperPyPath); err != nil {
			result["passed"] = false
			result["error"] = err.Error()
			return "", "", result, false
		}

		return finalSkillMdPath, finalHelperPyPath, result, true
	}

	result := map[string]interface{}{
		"capability":     spec,
		"slug":           slug,
		"test":           "llm_generate+safety_filter+py_compile+self_test+mutation_verify",
		"passed":         false,
		"attempts":       attempts,
		"repaired":       false,
		"safety_passed":  safetyPassed,
		"compile_output": lastCompileOut,
		"test_output":    lastTestOut,
		"error":          lastErr,
	}
	if lastMutationReport != nil {
		result["test_telemetry"] = lastMutationReport.OriginalRun
		result["mutation_verification"] = lastMutationReport
	}
	if len(lastViolations) > 0 {
		result["safety_violations"] = lastViolations
	}
	return "", "", result, false
}
