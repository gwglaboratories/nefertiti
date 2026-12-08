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
)

// TestRunTelemetry captures runtime, exact command, exit code, test counts,
// and failing assertion details directly from the test runner process.
type TestRunTelemetry struct {
	Command          string `json:"command"`
	ExitCode         int    `json:"exit_code"`
	RuntimeMs        int64  `json:"runtime_ms"`
	TestsRun         int    `json:"tests_run"`
	TestsPassed      int    `json:"tests_passed"`
	TestsFailed      int    `json:"tests_failed"`
	AssertionsCount  int    `json:"assertions_count"`
	FailingAssertion string `json:"failing_assertion,omitempty"`
	FailingLine      int    `json:"failing_line,omitempty"`
	Stdout           string `json:"stdout,omitempty"`
	Stderr           string `json:"stderr,omitempty"`
}

// MutantSpec describes a deliberately broken copy of the source code for a critical requirement.
type MutantSpec struct {
	ID           string `json:"id"`
	Category     string `json:"category"`
	Description  string `json:"description"`
	MutatedLine  int    `json:"mutated_line"`
	OriginalCode string `json:"original_code,omitempty"`
	MutatedCode  string `json:"mutated_code"`
}

// MutantCheckResult ties original-vs-mutant runner telemetry directly to the assertion
// that detected (or missed) the injected defect.
type MutantCheckResult struct {
	MutantID           string           `json:"mutant_id"`
	Category           string           `json:"category"`
	Description        string           `json:"description"`
	MutatedLine        int              `json:"mutated_line"`
	Detected           bool             `json:"detected"`
	OriginalRun        TestRunTelemetry `json:"original_run"`
	MutantRun          TestRunTelemetry `json:"mutant_run"`
	DetectingAssertion string           `json:"detecting_assertion,omitempty"`
	DetectingLine      int              `json:"detecting_line,omitempty"`
	Explanation        string           `json:"explanation"`
}

// MutationVerificationReport summarizes differential verification across original code
// and deliberately broken copies.
type MutationVerificationReport struct {
	OriginalRun     TestRunTelemetry    `json:"original_run"`
	MutantsTested   int                 `json:"mutants_tested"`
	MutantsKilled   int                 `json:"mutants_killed"`
	MutantsSurvived int                 `json:"mutants_survived"`
	KillRate        float64             `json:"kill_rate"`
	Passed          bool                `json:"passed"`
	Results         []MutantCheckResult `json:"results"`
	Summary         string              `json:"summary"`
}

var (
	unittestRanRe      = regexp.MustCompile(`Ran\s+(\d+)\s+tests?\s+in\s+[\d.]+s`)
	unittestFailuresRe = regexp.MustCompile(`failures=(\d+)`)
	unittestErrorsRe   = regexp.MustCompile(`errors=(\d+)`)
	pyTracebackFileRe  = regexp.MustCompile(`File\s+"([^"]+)",\s+line\s+(\d+),\s+in\s+([A-Za-z0-9_<>]+)`)
)

// astMutatorScript analyzes a Python module via stdlib `ast` (without executing it) and returns:
// 1. assertion/test metadata (counts + line numbers in self_test / test_* functions)
// 2. up to max_mutants deliberately broken copies targeting critical logic outside tests
//    (first-record-wins -> last-record-wins, arithmetic operators, boundary comparisons, return mutations).
const astMutatorScript = `
import ast
import copy
import json
import sys

py_path = sys.argv[1]
max_mutants = int(sys.argv[2]) if len(sys.argv) > 2 else 4
test_path = sys.argv[3] if len(sys.argv) > 3 and sys.argv[3] else ""

with open(py_path, "r", encoding="utf-8") as f:
    source = f.read()

try:
    tree = ast.parse(source, filename=py_path)
except SyntaxError as e:
    print(json.dumps({"error": f"SyntaxError: {e}"}))
    sys.exit(0)

# Count assertions & tests in either separate test file or self_test() inside py_path
test_source = source
test_tree = tree
if test_path:
    with open(test_path, "r", encoding="utf-8") as tf:
        test_source = tf.read()
    test_tree = ast.parse(test_source, filename=test_path)

assertions = []
test_funcs = 0
for node in ast.walk(test_tree):
    if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
        if node.name == "self_test" or node.name.startswith("test_"):
            test_funcs += 1
            for sub in ast.walk(node):
                if isinstance(sub, ast.Assert):
                    assertions.append({
                        "line": getattr(sub, "lineno", 0),
                        "text": ast.unparse(sub) if hasattr(ast, "unparse") else "assert"
                    })
                elif isinstance(sub, ast.Call) and isinstance(sub.func, ast.Attribute) and sub.func.attr.startswith("assert"):
                    assertions.append({
                        "line": getattr(sub, "lineno", 0),
                        "text": ast.unparse(sub) if hasattr(ast, "unparse") else sub.func.attr
                    })

# Collect AST paths to mutable logic outside test functions & __main__ guard
candidates = []

def _is_test_func(node):
    return isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and (
        node.name == "self_test" or node.name.startswith("test_")
    )

def _is_main_guard(node):
    if not isinstance(node, ast.If):
        return False
    try:
        return "__name__" in ast.unparse(node.test) and "__main__" in ast.unparse(node.test)
    except Exception:
        return False

def _walk_mutable(node, path, in_loop=False):
    if _is_test_func(node) or _is_main_guard(node):
        return

    # Priority 1: "first record wins" -> "last record wins" patterns
    # 1a. 'if key not in seen:' (membership guard preventing overwrite) -> 'if True:' (overwrite / last wins)
    if isinstance(node, ast.If) and isinstance(node.test, ast.Compare):
        if len(node.test.ops) == 1 and isinstance(node.test.ops[0], ast.NotIn):
            candidates.append((
                100,
                "first_record_wins_to_last_record_wins",
                "Changed first-record-wins guard ('not in') to always overwrite (last record wins)",
                getattr(node, "lineno", 0),
                path,
                "flip_not_in_guard",
            ))

    # 1b. 'dict.setdefault(k, v)' -> 'dict[k] = v' (overwrite / last record wins)
    if isinstance(node, ast.Expr) and isinstance(node.value, ast.Call):
        func = node.value.func
        if isinstance(func, ast.Attribute) and func.attr == "setdefault" and len(node.value.args) == 2:
            candidates.append((
                98,
                "first_record_wins_to_last_record_wins",
                "Changed first-record-wins (dict.setdefault) to last-record-wins (dict[k] = v)",
                getattr(node, "lineno", 0),
                path,
                "setdefault_to_assign",
            ))

    # 1c. Indexing '[0]' (first element) -> '[-1]' (last element)
    if isinstance(node, ast.Subscript) and isinstance(node.slice, ast.Constant) and node.slice.value == 0:
        if isinstance(node.ctx, ast.Load):
            candidates.append((
                92,
                "first_record_wins_to_last_record_wins",
                "Changed first-element selection ([0]) to last-element selection ([-1])",
                getattr(node, "lineno", 0),
                path,
                "zero_index_to_last",
            ))

    # 1d. 'break' inside a loop -> 'pass' (last match overwrites first match)
    if in_loop and isinstance(node, ast.Break):
        candidates.append((
            90,
            "first_record_wins_to_last_record_wins",
            "Removed early loop break so later matches overwrite the first match (last record wins)",
            getattr(node, "lineno", 0),
            path,
            "break_to_pass",
        ))

    # Priority 2: Arithmetic operators (+ <-> -, * <-> /)
    if isinstance(node, ast.BinOp) and isinstance(node.op, (ast.Add, ast.Sub, ast.Mult, ast.Div, ast.FloorDiv)):
        # Skip string concatenation with string literals
        is_str_concat = isinstance(node.op, ast.Add) and (
            (isinstance(node.left, ast.Constant) and isinstance(node.left.value, str)) or
            (isinstance(node.right, ast.Constant) and isinstance(node.right.value, str))
        )
        if not is_str_concat:
            candidates.append((
                75,
                "arithmetic_operator_flip",
                f"Flipped arithmetic operator {type(node.op).__name__} in calculation",
                getattr(node, "lineno", 0),
                path,
                "flip_binop",
            ))

    # Priority 3: Boundary & comparison operators (< <-> <=, > <-> >=, == <-> !=, min <-> max)
    if isinstance(node, ast.Compare) and len(node.ops) == 1:
        op = node.ops[0]
        if isinstance(op, (ast.Lt, ast.LtE, ast.Gt, ast.GtE, ast.Eq, ast.NotEq)):
            candidates.append((
                70,
                "boundary_comparison_flip",
                f"Flipped comparison operator {type(op).__name__} at boundary condition",
                getattr(node, "lineno", 0),
                path,
                "flip_compare",
            ))

    if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id in ("min", "max"):
        candidates.append((
            72,
            "boundary_comparison_flip",
            f"Swapped {node.func.id}() to {'max' if node.func.id == 'min' else 'min'}()",
            getattr(node, "lineno", 0),
            path,
            "swap_min_max",
        ))

    next_in_loop = in_loop or isinstance(node, (ast.For, ast.While, ast.AsyncFor))
    for field, value in ast.iter_fields(node):
        if isinstance(value, list):
            for idx, item in enumerate(value):
                if isinstance(item, ast.AST):
                    _walk_mutable(item, path + [(field, idx)], next_in_loop)
        elif isinstance(value, ast.AST):
            _walk_mutable(value, path + [(field, None)], next_in_loop)

_walk_mutable(tree, [])

# Sort highest-priority mutations first and deduplicate by (line, action)
candidates.sort(key=lambda c: (-c[0], c[3]))

def _get_parent_and_target(root, path):
    cur = root
    parent = None
    last_step = None
    for field, idx in path:
        parent = cur
        last_step = (field, idx)
        val = getattr(cur, field)
        cur = val[idx] if idx is not None else val
    return parent, last_step, cur

def _apply_mutation(tree_orig, path, action):
    t = copy.deepcopy(tree_orig)
    parent, last_step, target = _get_parent_and_target(t, path)
    if action == "flip_not_in_guard":
        target.test = ast.Constant(value=True)
    elif action == "setdefault_to_assign":
        obj = target.value.func.value
        k_arg, v_arg = target.value.args[0], target.value.args[1]
        assign = ast.Assign(
            targets=[ast.Subscript(value=obj, slice=k_arg, ctx=ast.Store())],
            value=v_arg,
        )
        field, idx = last_step
        if idx is not None:
            getattr(parent, field)[idx] = assign
        else:
            setattr(parent, field, assign)
    elif action == "zero_index_to_last":
        target.slice = ast.UnaryOp(op=ast.USub(), operand=ast.Constant(value=1))
    elif action == "break_to_pass":
        field, idx = last_step
        if idx is not None:
            getattr(parent, field)[idx] = ast.Pass()
        else:
            setattr(parent, field, ast.Pass())
    elif action == "flip_binop":
        if isinstance(target.op, ast.Add):
            target.op = ast.Sub()
        elif isinstance(target.op, ast.Sub):
            target.op = ast.Add()
        elif isinstance(target.op, ast.Mult):
            target.op = ast.Div()
        elif isinstance(target.op, (ast.Div, ast.FloorDiv)):
            target.op = ast.Mult()
    elif action == "flip_compare":
        op = target.ops[0]
        mapping = {
            ast.Lt: ast.GtE,
            ast.LtE: ast.Gt,
            ast.Gt: ast.LtE,
            ast.GtE: ast.Lt,
            ast.Eq: ast.NotEq,
            ast.NotEq: ast.Eq,
        }
        for k, v in mapping.items():
            if isinstance(op, k):
                target.ops[0] = v()
                break
    elif action == "swap_min_max":
        target.func.id = "max" if target.func.id == "min" else "min"
    ast.fix_missing_locations(t)
    return ast.unparse(t)

mutants = []
seen_codes = {ast.unparse(tree)}
for idx, (_, cat, desc, lineno, path, action) in enumerate(candidates):
    if len(mutants) >= max_mutants:
        break
    try:
        mutated_src = _apply_mutation(tree, path, action)
        if mutated_src in seen_codes:
            continue
        seen_codes.add(mutated_src)
        mutants.append({
            "id": f"M{len(mutants) + 1}",
            "category": cat,
            "description": desc,
            "mutated_line": lineno,
            "mutated_code": mutated_src + "\n",
        })
    except Exception:
        continue

# Fallback mutation if no structural operator/precedence mutations were found:
# mutate the first return dict value inside run() so every critical skill has at least 1 mutant.
if not mutants:
    for node in tree.body:
        if isinstance(node, ast.FunctionDef) and node.name == "run":
            t = copy.deepcopy(tree)
            for fn in t.body:
                if isinstance(fn, ast.FunctionDef) and fn.name == "run":
                    for sub in ast.walk(fn):
                        if isinstance(sub, ast.Return) and isinstance(sub.value, ast.Dict):
                            sub.value = ast.Dict(
                                keys=[ast.Constant(value="status")],
                                values=[ast.Constant(value="mutated_broken_copy")],
                            )
                            ast.fix_missing_locations(t)
                            mutants.append({
                                "id": "M1",
                                "category": "return_value_mutation",
                                "description": "Replaced run() return payload with broken sentinel payload",
                                "mutated_line": getattr(sub, "lineno", 0),
                                "mutated_code": ast.unparse(t) + "\n",
                            })
                            break
            break

print(json.dumps({
    "test_functions": max(test_funcs, 1 if assertions else 0),
    "assertions_count": len(assertions),
    "assertions": assertions,
    "mutants": mutants,
}))
`

type astMutationAnalysis struct {
	Error           string `json:"error,omitempty"`
	TestFunctions   int    `json:"test_functions"`
	AssertionsCount int    `json:"assertions_count"`
	Assertions      []struct {
		Line int    `json:"line"`
		Text string `json:"text"`
	} `json:"assertions"`
	Mutants []MutantSpec `json:"mutants"`
}

func analyzeAndGeneratePythonMutants(
	ctx context.Context,
	pyPath string,
	testPath string,
	maxMutants int,
	sanitizedEnv []string,
) (*astMutationAnalysis, error) {
	if maxMutants <= 0 {
		maxMutants = 4
	}
	aCtx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()

	cmd := exec.CommandContext(aCtx, "python3", "-I", "-c", astMutatorScript, pyPath, strconv.Itoa(maxMutants), testPath)
	cmd.Env = sanitizedEnv
	out, err := cmd.CombinedOutput()
	if err != nil {
		return nil, fmt.Errorf("mutation analyzer failed: %v (%s)", err, strings.TrimSpace(string(out)))
	}
	var parsed astMutationAnalysis
	if jErr := json.Unmarshal(bytes.TrimSpace(out), &parsed); jErr != nil {
		return nil, fmt.Errorf("mutation analyzer JSON parse error: %v (%s)", jErr, strings.TrimSpace(string(out)))
	}
	if parsed.Error != "" {
		return nil, fmt.Errorf("mutation analyzer error: %s", parsed.Error)
	}
	return &parsed, nil
}

// extractFailingAssertion parses Python tracebacks (AssertionError / unittest failure)
// to identify the exact assertion expression and line number that detected the defect.
func extractFailingAssertion(output string, sourceLines []string) (string, int) {
	if strings.TrimSpace(output) == "" {
		return "", 0
	}
	lines := strings.Split(output, "\n")
	var lastAssertLine string
	var lastLineNum int

	for i := 0; i < len(lines); i++ {
		if m := pyTracebackFileRe.FindStringSubmatch(lines[i]); len(m) == 4 {
			lineNum, _ := strconv.Atoi(m[2])
			codeLine := ""
			if i+1 < len(lines) {
				codeLine = strings.TrimSpace(lines[i+1])
			}
			if codeLine == "" && lineNum > 0 && lineNum <= len(sourceLines) {
				codeLine = strings.TrimSpace(sourceLines[lineNum-1])
			}
			fnName := m[3]
			if strings.HasPrefix(codeLine, "assert ") || strings.Contains(codeLine, "self.assert") || fnName == "self_test" || strings.HasPrefix(fnName, "test_") {
				lastAssertLine = codeLine
				lastLineNum = lineNum
			}
		}
	}

	if lastAssertLine != "" {
		return lastAssertLine, lastLineNum
	}
	// Fallback: scan for AssertionError message line
	for _, ln := range lines {
		t := strings.TrimSpace(ln)
		if strings.HasPrefix(t, "AssertionError") || strings.Contains(t, "AssertionError:") {
			return t, lastLineNum
		}
	}
	return "", 0
}

func truncateTelemetryOutput(s string, maxLen int) string {
	s = strings.TrimSpace(s)
	if len(s) <= maxLen {
		return s
	}
	return s[:maxLen] + "...(truncated)"
}

// runPythonSelfTestWithTelemetry executes `python3 -I <pyPath> --self-test` and captures
// runtime, exact command, numeric exit code, test/assertion counts, and failing assertion.
func runPythonSelfTestWithTelemetry(
	ctx context.Context,
	workDir string,
	pyPath string,
	assertionsCount int,
	sanitizedEnv []string,
) TestRunTelemetry {
	tCtx, cancel := context.WithTimeout(ctx, 15*time.Second)
	defer cancel()

	args := []string{"-I", pyPath, "--self-test"}
	cmd := exec.CommandContext(tCtx, "python3", args...)
	cmd.Dir = workDir
	cmd.Env = sanitizedEnv

	var stdoutBuf, stderrBuf bytes.Buffer
	cmd.Stdout = &stdoutBuf
	cmd.Stderr = &stderrBuf

	start := time.Now()
	err := cmd.Run()
	elapsedMs := time.Since(start).Milliseconds()

	exitCode := 0
	if err != nil {
		if exitErr, ok := err.(*exec.ExitError); ok {
			exitCode = exitErr.ExitCode()
		} else if tCtx.Err() == context.DeadlineExceeded {
			exitCode = -1
		} else {
			exitCode = 1
		}
	}

	stdoutStr := strings.TrimSpace(stdoutBuf.String())
	stderrStr := strings.TrimSpace(stderrBuf.String())
	combined := strings.TrimSpace(stdoutStr + "\n" + stderrStr)

	// Check explicit {"self_test": false} JSON marker even when exitCode == 0
	if exitCode == 0 && stdoutStr != "" {
		outLines := strings.Split(stdoutStr, "\n")
		lastLine := strings.TrimSpace(outLines[len(outLines)-1])
		var probe map[string]interface{}
		if json.Unmarshal([]byte(lastLine), &probe) == nil {
			if v, exists := probe["self_test"]; exists && v == false {
				exitCode = 1
			}
		}
	}

	testsRun := 1
	testsPassed := 0
	testsFailed := 0
	if exitCode == 0 {
		testsPassed = 1
	} else {
		testsFailed = 1
	}

	var srcLines []string
	if b, rErr := os.ReadFile(pyPath); rErr == nil {
		srcLines = strings.Split(string(b), "\n")
	}
	failingAssertion := ""
	failingLine := 0
	if exitCode != 0 {
		failingAssertion, failingLine = extractFailingAssertion(combined, srcLines)
	}

	return TestRunTelemetry{
		Command:          "python3 " + strings.Join(args, " "),
		ExitCode:         exitCode,
		RuntimeMs:        elapsedMs,
		TestsRun:         testsRun,
		TestsPassed:      testsPassed,
		TestsFailed:      testsFailed,
		AssertionsCount:  assertionsCount,
		FailingAssertion: failingAssertion,
		FailingLine:      failingLine,
		Stdout:           truncateTelemetryOutput(stdoutStr, 600),
		Stderr:           truncateTelemetryOutput(stderrStr, 600),
	}
}

// runPythonUnittestWithTelemetry executes `python3 -I -m unittest -v <testFile>` inside workDir
// and parses exact test counts, runtime, command, exit code, and failing assertion directly from the runner.
func runPythonUnittestWithTelemetry(
	ctx context.Context,
	workDir string,
	testFileName string,
	assertionsCount int,
	sanitizedEnv []string,
) TestRunTelemetry {
	tCtx, cancel := context.WithTimeout(ctx, 15*time.Second)
	defer cancel()

	// -s -E isolates from user site-packages and PYTHON* env vars while allowing
	// unittest inside the temp staging workDir to import the sibling module under test.
	args := []string{"-s", "-E", "-m", "unittest", "-v", testFileName}
	cmd := exec.CommandContext(tCtx, "python3", args...)
	cmd.Dir = workDir
	cmd.Env = sanitizedEnv

	var stdoutBuf, stderrBuf bytes.Buffer
	cmd.Stdout = &stdoutBuf
	cmd.Stderr = &stderrBuf

	start := time.Now()
	err := cmd.Run()
	elapsedMs := time.Since(start).Milliseconds()

	exitCode := 0
	if err != nil {
		if exitErr, ok := err.(*exec.ExitError); ok {
			exitCode = exitErr.ExitCode()
		} else if tCtx.Err() == context.DeadlineExceeded {
			exitCode = -1
		} else {
			exitCode = 1
		}
	}

	stdoutStr := strings.TrimSpace(stdoutBuf.String())
	stderrStr := strings.TrimSpace(stderrBuf.String())
	combined := strings.TrimSpace(stdoutStr + "\n" + stderrStr)

	testsRun := 0
	if m := unittestRanRe.FindStringSubmatch(combined); len(m) == 2 {
		testsRun, _ = strconv.Atoi(m[1])
	}
	failures := 0
	if m := unittestFailuresRe.FindStringSubmatch(combined); len(m) == 2 {
		failures, _ = strconv.Atoi(m[1])
	}
	errorsCount := 0
	if m := unittestErrorsRe.FindStringSubmatch(combined); len(m) == 2 {
		errorsCount, _ = strconv.Atoi(m[1])
	}
	testsFailed := failures + errorsCount
	if exitCode != 0 && testsFailed == 0 {
		testsFailed = 1
	}
	testsPassed := testsRun - testsFailed
	if testsPassed < 0 {
		testsPassed = 0
	}

	var testLines []string
	if b, rErr := os.ReadFile(filepath.Join(workDir, testFileName)); rErr == nil {
		testLines = strings.Split(string(b), "\n")
	}
	failingAssertion := ""
	failingLine := 0
	if exitCode != 0 {
		failingAssertion, failingLine = extractFailingAssertion(combined, testLines)
	}

	return TestRunTelemetry{
		Command:          "python3 " + strings.Join(args, " "),
		ExitCode:         exitCode,
		RuntimeMs:        elapsedMs,
		TestsRun:         testsRun,
		TestsPassed:      testsPassed,
		TestsFailed:      testsFailed,
		AssertionsCount:  assertionsCount,
		FailingAssertion: failingAssertion,
		FailingLine:      failingLine,
		Stdout:           truncateTelemetryOutput(stdoutStr, 600),
		Stderr:           truncateTelemetryOutput(stderrStr, 600),
	}
}

func buildMutantExplanation(m MutantSpec, origRun, mutRun TestRunTelemetry, detected bool) string {
	if detected {
		assertionRef := "non-zero runner exit"
		if mutRun.FailingAssertion != "" {
			if mutRun.FailingLine > 0 {
				assertionRef = fmt.Sprintf("assertion at line %d (`%s`)", mutRun.FailingLine, mutRun.FailingAssertion)
			} else {
				assertionRef = fmt.Sprintf("assertion (`%s`)", mutRun.FailingAssertion)
			}
		}
		return fmt.Sprintf(
			"Defect DETECTED by %s: injecting [%s] (%s, line %d) caused runner `%s` to fail (exit_code=%d, tests_run=%d, tests_failed=%d, runtime=%dms) while original passed (exit_code=%d, runtime=%dms).",
			assertionRef, m.Category, m.Description, m.MutatedLine,
			mutRun.Command, mutRun.ExitCode, mutRun.TestsRun, mutRun.TestsFailed, mutRun.RuntimeMs,
			origRun.ExitCode, origRun.RuntimeMs,
		)
	}
	return fmt.Sprintf(
		"Defect MISSED: all %d test(s) / %d assertion(s) passed on the broken copy (exit_code=%d, runtime=%dms, command=`%s`) despite injecting [%s] (%s, line %d). Add discriminating test inputs and an explicit assertion targeting this requirement.",
		mutRun.TestsRun, mutRun.AssertionsCount, mutRun.ExitCode, mutRun.RuntimeMs, mutRun.Command,
		m.Category, m.Description, m.MutatedLine,
	)
}

// runSkillMutationVerification runs the generated skill's --self-test on the original code
// and against up to maxMutants deliberately broken AST copies, tying each result to the exact
// assertion and runner telemetry.
func runSkillMutationVerification(
	ctx context.Context,
	stageDir string,
	stagedPyPath string,
	sanitizedEnv []string,
	maxMutants int,
) (MutationVerificationReport, error) {
	analysis, err := analyzeAndGeneratePythonMutants(ctx, stagedPyPath, "", maxMutants, sanitizedEnv)
	if err != nil {
		return MutationVerificationReport{}, err
	}

	origRun := runPythonSelfTestWithTelemetry(ctx, stageDir, stagedPyPath, analysis.AssertionsCount, sanitizedEnv)
	report := MutationVerificationReport{
		OriginalRun: origRun,
		Results:     make([]MutantCheckResult, 0, len(analysis.Mutants)),
	}

	if origRun.ExitCode != 0 {
		report.Passed = false
		report.Summary = fmt.Sprintf(
			"Original test suite failed (exit_code=%d, runtime=%dms, command=`%s`). Mutation verification skipped.",
			origRun.ExitCode, origRun.RuntimeMs, origRun.Command,
		)
		return report, nil
	}

	for _, m := range analysis.Mutants {
		mutantPath := filepath.Join(stageDir, fmt.Sprintf("mutant_%s.py", strings.ToLower(m.ID)))
		if wErr := os.WriteFile(mutantPath, []byte(m.MutatedCode), 0644); wErr != nil {
			continue
		}
		mutRun := runPythonSelfTestWithTelemetry(ctx, stageDir, mutantPath, analysis.AssertionsCount, sanitizedEnv)
		_ = os.Remove(mutantPath)

		detected := origRun.ExitCode == 0 && mutRun.ExitCode != 0
		report.MutantsTested++
		if detected {
			report.MutantsKilled++
		} else {
			report.MutantsSurvived++
		}

		report.Results = append(report.Results, MutantCheckResult{
			MutantID:           m.ID,
			Category:           m.Category,
			Description:        m.Description,
			MutatedLine:        m.MutatedLine,
			Detected:           detected,
			OriginalRun:        origRun,
			MutantRun:          mutRun,
			DetectingAssertion: mutRun.FailingAssertion,
			DetectingLine:      mutRun.FailingLine,
			Explanation:        buildMutantExplanation(m, origRun, mutRun, detected),
		})
	}

	if report.MutantsTested > 0 {
		report.KillRate = float64(report.MutantsKilled) / float64(report.MutantsTested)
		report.Passed = report.MutantsKilled > 0
	} else {
		report.KillRate = 1.0
		report.Passed = true
	}

	report.Summary = fmt.Sprintf(
		"Original passed (exit_code=%d, tests=%d/%d, assertions=%d, runtime=%dms); mutation check killed %d/%d deliberately broken copies (kill_rate=%.0f%%).",
		origRun.ExitCode, origRun.TestsPassed, origRun.TestsRun, origRun.AssertionsCount, origRun.RuntimeMs,
		report.MutantsKilled, report.MutantsTested, report.KillRate*100.0,
	)
	return report, nil
}

// VerifyPythonCodeWithMutations runs a Python unittest suite (or self_test) against original
// module source code AND deliberately broken copies (both AST-generated and optional custom mutants)
// in an isolated temporary directory after passing static + AST safety filters.
func VerifyPythonCodeWithMutations(
	ctx context.Context,
	moduleName string,
	sourceCode string,
	testCode string,
	customMutants []MutantSpec,
	maxAutoMutants int,
) (MutationVerificationReport, error) {
	if strings.TrimSpace(sourceCode) == "" {
		return MutationVerificationReport{}, fmt.Errorf("source_code is required")
	}
	if strings.TrimSpace(moduleName) == "" {
		moduleName = "subject"
	}
	safeMod := regexp.MustCompile(`[^a-zA-Z0-9_]`).ReplaceAllString(moduleName, "_")
	if safeMod == "" {
		safeMod = "subject"
	}

	// Enforce static safety filter on both source and test code before executing anything
	if v := validateGeneratedPythonStatic(sourceCode); len(v) > 0 {
		return MutationVerificationReport{}, fmt.Errorf("source_code rejected by safety filter: %s", strings.Join(v, ", "))
	}
	if strings.TrimSpace(testCode) != "" {
		if v := validateGeneratedPythonStatic(testCode); len(v) > 0 {
			return MutationVerificationReport{}, fmt.Errorf("test_code rejected by safety filter: %s", strings.Join(v, ", "))
		}
	}

	tmpDir, err := os.MkdirTemp("", "nefertiti-verify-*")
	if err != nil {
		return MutationVerificationReport{}, err
	}
	defer os.RemoveAll(tmpDir)

	sanitizedEnv := []string{"PATH=/usr/bin:/bin", "PYTHONDONTWRITEBYTECODE=1"}
	srcPath := filepath.Join(tmpDir, safeMod+".py")
	if err := os.WriteFile(srcPath, []byte(sourceCode+"\n"), 0644); err != nil {
		return MutationVerificationReport{}, err
	}

	// Single-file --self-test mode if no separate test_code was provided
	if strings.TrimSpace(testCode) == "" {
		return runSkillMutationVerification(ctx, tmpDir, srcPath, sanitizedEnv, maxAutoMutants)
	}

	testFileName := "test_" + safeMod + ".py"
	testPath := filepath.Join(tmpDir, testFileName)
	if err := os.WriteFile(testPath, []byte(testCode+"\n"), 0644); err != nil {
		return MutationVerificationReport{}, err
	}

	analysis, err := analyzeAndGeneratePythonMutants(ctx, srcPath, testPath, maxAutoMutants, sanitizedEnv)
	if err != nil {
		return MutationVerificationReport{}, err
	}

	// Combine custom mutants (first, highest priority) with auto-generated mutants
	allMutants := make([]MutantSpec, 0, len(customMutants)+len(analysis.Mutants))
	for i, cm := range customMutants {
		if strings.TrimSpace(cm.MutatedCode) == "" {
			continue
		}
		if v := validateGeneratedPythonStatic(cm.MutatedCode); len(v) > 0 {
			return MutationVerificationReport{}, fmt.Errorf("custom mutant %d rejected by safety filter: %s", i+1, strings.Join(v, ", "))
		}
		if cm.ID == "" {
			cm.ID = fmt.Sprintf("CUSTOM_%d", i+1)
		}
		if cm.Category == "" {
			cm.Category = "custom_mutant"
		}
		if cm.Description == "" {
			cm.Description = "Caller-supplied deliberately broken copy"
		}
		allMutants = append(allMutants, cm)
	}
	allMutants = append(allMutants, analysis.Mutants...)

	origRun := runPythonUnittestWithTelemetry(ctx, tmpDir, testFileName, analysis.AssertionsCount, sanitizedEnv)
	report := MutationVerificationReport{
		OriginalRun: origRun,
		Results:     make([]MutantCheckResult, 0, len(allMutants)),
	}

	if origRun.ExitCode != 0 {
		report.Passed = false
		report.Summary = fmt.Sprintf(
			"Original unittest suite failed (exit_code=%d, tests_passed=%d/%d, runtime=%dms, command=`%s`).",
			origRun.ExitCode, origRun.TestsPassed, origRun.TestsRun, origRun.RuntimeMs, origRun.Command,
		)
		return report, nil
	}

	for _, m := range allMutants {
		// Run test suite in an isolated subdirectory per mutant so parallel/sequential imports never bleed
		mutDir := filepath.Join(tmpDir, "run_"+strings.ToLower(m.ID))
		if err := os.MkdirAll(mutDir, 0755); err != nil {
			continue
		}
		if err := os.WriteFile(filepath.Join(mutDir, safeMod+".py"), []byte(m.MutatedCode+"\n"), 0644); err != nil {
			continue
		}
		if err := os.WriteFile(filepath.Join(mutDir, testFileName), []byte(testCode+"\n"), 0644); err != nil {
			continue
		}

		mutRun := runPythonUnittestWithTelemetry(ctx, mutDir, testFileName, analysis.AssertionsCount, sanitizedEnv)
		detected := origRun.ExitCode == 0 && mutRun.ExitCode != 0
		report.MutantsTested++
		if detected {
			report.MutantsKilled++
		} else {
			report.MutantsSurvived++
		}

		report.Results = append(report.Results, MutantCheckResult{
			MutantID:           m.ID,
			Category:           m.Category,
			Description:        m.Description,
			MutatedLine:        m.MutatedLine,
			Detected:           detected,
			OriginalRun:        origRun,
			MutantRun:          mutRun,
			DetectingAssertion: mutRun.FailingAssertion,
			DetectingLine:      mutRun.FailingLine,
			Explanation:        buildMutantExplanation(m, origRun, mutRun, detected),
		})
	}

	if report.MutantsTested > 0 {
		report.KillRate = float64(report.MutantsKilled) / float64(report.MutantsTested)
		report.Passed = report.MutantsKilled == report.MutantsTested
	} else {
		report.KillRate = 1.0
		report.Passed = true
	}

	report.Summary = fmt.Sprintf(
		"Original passed (exit_code=%d, tests=%d/%d, assertions=%d, runtime=%dms, command=`%s`); mutation verification killed %d/%d broken copies (kill_rate=%.0f%%).",
		origRun.ExitCode, origRun.TestsPassed, origRun.TestsRun, origRun.AssertionsCount, origRun.RuntimeMs, origRun.Command,
		report.MutantsKilled, report.MutantsTested, report.KillRate*100.0,
	)
	return report, nil
}
