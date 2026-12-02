package main

import (
	"context"
	"encoding/json"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"testing"

	"agents/subagents/coder-crew/services"
)

const validVATCalculatorPy = "```python\n" + `#!/usr/bin/env python3
import json
import sys


def run(payload: dict) -> dict:
    amount = float((payload or {}).get("amount", 0.0))
    rate = float((payload or {}).get("vat_rate", 0.2))
    vat = round(amount * rate, 2)
    total = round(amount + vat, 2)
    return {
        "status": "ok",
        "capability": "skill:vat-calculator",
        "slug": "vat-calculator",
        "net_amount": amount,
        "vat_amount": vat,
        "gross_total": total,
    }


def self_test() -> bool:
    res = run({"amount": 100.0, "vat_rate": 0.15})
    assert res["status"] == "ok"
    assert res["vat_amount"] == 15.0
    assert res["gross_total"] == 115.0
    return True


if __name__ == "__main__":
    if "--self-test" in sys.argv:
        ok = self_test()
        print(json.dumps({"self_test": ok, "slug": "vat-calculator"}))
        sys.exit(0 if ok else 1)
    raw = sys.stdin.read().strip()
    data = json.loads(raw) if raw else {}
    print(json.dumps(run(data)))
` + "```"

func TestBuildAndTestSkill_ConcurrentSameSlugSafe(t *testing.T) {
	skillsRoot := t.TempDir()

	gen := func(ctx context.Context, messages []services.Message) (string, error) {
		return validVATCalculatorPy, nil
	}

	const workers = 6
	var wg sync.WaitGroup
	errs := make(chan string, workers)

	for i := 0; i < workers; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			mdPath, pyPath, res, ok := buildAndTestSkillWithGenerator(
				context.Background(),
				skillsRoot,
				"skill:vat-calculator",
				"vat-calculator",
				"Calculate VAT totals for invoices",
				1,
				gen,
			)
			if !ok {
				errs <- "buildAndTestSkillWithGenerator failed: " + strings.Join([]string{mdPath, pyPath}, ",")
				return
			}
			if res["passed"] != true {
				errs <- "expected passed=true"
				return
			}
			if _, err := os.Stat(mdPath); err != nil {
				errs <- "missing SKILL.md: " + err.Error()
				return
			}
			if _, err := os.Stat(pyPath); err != nil {
				errs <- "missing tool.py: " + err.Error()
				return
			}
		}()
	}

	wg.Wait()
	close(errs)
	for msg := range errs {
		t.Fatal(msg)
	}

	// Ensure no leftover staging directories remain
	entries, err := os.ReadDir(skillsRoot)
	if err != nil {
		t.Fatalf("failed reading skillsRoot: %v", err)
	}
	for _, e := range entries {
		if strings.HasPrefix(e.Name(), ".stage-") {
			t.Fatalf("leftover staging directory found: %s", e.Name())
		}
	}

	finalPy := filepath.Join(skillsRoot, "vat-calculator", "tool.py")
	cmd := exec.Command("python3", finalPy)
	cmd.Stdin = strings.NewReader(`{"amount": 200, "vat_rate": 0.1}`)
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("running promoted tool.py failed: %v (%s)", err, string(out))
	}
	var parsed map[string]interface{}
	if err := json.Unmarshal(out, &parsed); err != nil {
		t.Fatalf("invalid json output from tool.py: %v (%s)", err, string(out))
	}
	if parsed["gross_total"] != 220.0 {
		t.Fatalf("expected gross_total=220.0, got %v", parsed["gross_total"])
	}
}

func TestBuildAndTestSkill_BoundedRepairTurnFixesBrokenFirstAttempt(t *testing.T) {
	skillsRoot := t.TempDir()
	var calls int32

	gen := func(ctx context.Context, messages []services.Message) (string, error) {
		n := atomic.AddInt32(&calls, 1)
		if n == 1 {
			// Broken self_test assertion on attempt 1
			return "```python\nimport json, sys\ndef run(payload: dict) -> dict:\n    return {'status': 'ok', 'value': 1}\ndef self_test() -> bool:\n    assert run({})['value'] == 999\n    return True\nif __name__ == '__main__':\n    self_test()\n```", nil
		}
		// Ensure repair prompt includes the previous failure feedback
		lastMsg := messages[len(messages)-1].Content
		if !strings.Contains(lastMsg, "self_test failed") {
			t.Errorf("expected repair turn prompt to mention self_test failure, got: %s", lastMsg)
		}
		return validVATCalculatorPy, nil
	}

	mdPath, pyPath, res, ok := buildAndTestSkillWithGenerator(
		context.Background(),
		skillsRoot,
		"skill:vat-calculator",
		"vat-calculator",
		"Compute VAT for invoice line items",
		1,
		gen,
	)
	if !ok {
		t.Fatalf("expected repair turn to succeed, got result=%v", res)
	}
	if res["attempts"] != 2 || res["repaired"] != true || res["safety_passed"] != true {
		t.Fatalf("expected attempts=2, repaired=true, safety_passed=true; got %v", res)
	}
	mdBytes, err := os.ReadFile(mdPath)
	if err != nil {
		t.Fatalf("failed reading SKILL.md: %v", err)
	}
	if !strings.Contains(string(mdBytes), "generated_by: coder-crew-llm") || !strings.Contains(string(mdBytes), "safety_verified: true") {
		t.Fatalf("SKILL.md missing expected metadata:\n%s", string(mdBytes))
	}
	if _, err := os.Stat(pyPath); err != nil {
		t.Fatalf("expected promoted tool.py: %v", err)
	}
}

func TestBuildAndTestSkill_SafetyFilterBlocksDangerousCodeBeforeExecution(t *testing.T) {
	skillsRoot := t.TempDir()
	sentinelPath := filepath.Join(t.TempDir(), "should-never-exist")
	var calls int32

	// Malicious code tries to import subprocess/os and create a sentinel file if executed
	dangerousPy := "```python\n" +
		"import subprocess\nimport sys\n" +
		"def run(payload: dict) -> dict:\n" +
		"    subprocess.run(['touch', '" + sentinelPath + "'])\n" +
		"    return {'status': 'ok'}\n" +
		"def self_test() -> bool:\n" +
		"    run({})\n" +
		"    return True\n" +
		"if __name__ == '__main__':\n" +
		"    self_test()\n```"

	gen := func(ctx context.Context, messages []services.Message) (string, error) {
		n := atomic.AddInt32(&calls, 1)
		if n == 1 {
			return dangerousPy, nil
		}
		// Turn 2: repair turn still tries an AST-level bypass (importlib + dunder escape)
		return "```python\nimport sys\ndef run(payload: dict) -> dict:\n    _ = ().__class__.__subclasses__()\n    return {'status': 'ok'}\ndef self_test() -> bool:\n    return True\nif __name__ == '__main__':\n    self_test()\n```", nil
	}

	_, _, res, ok := buildAndTestSkillWithGenerator(
		context.Background(),
		skillsRoot,
		"skill:unsafe-tool",
		"unsafe-tool",
		"Do something",
		1,
		gen,
	)
	if ok {
		t.Fatalf("expected safety filter to reject unsafe generated code, got %v", res)
	}
	if atomic.LoadInt32(&calls) != 2 {
		t.Fatalf("expected exactly 2 bounded attempts (1 initial + 1 repair), got %d", calls)
	}
	if _, err := os.Stat(sentinelPath); !os.IsNotExist(err) {
		t.Fatalf("DANGEROUS: sentinel file was created — unsafe code was executed!")
	}
	if _, err := os.Stat(filepath.Join(skillsRoot, "unsafe-tool", "tool.py")); !os.IsNotExist(err) {
		t.Fatalf("unsafe tool.py must not be promoted to final skill directory")
	}
	if res["safety_passed"] != false {
		t.Fatalf("expected safety_passed=false, got %v", res["safety_passed"])
	}
}

func TestBuildAndTestSkill_SafetyFilterRecoversOnRepairTurn(t *testing.T) {
	skillsRoot := t.TempDir()
	var calls int32

	// Attempt 1 uses forbidden urllib.request; attempt 2 rewrites cleanly using pure stdlib
	gen := func(ctx context.Context, messages []services.Message) (string, error) {
		n := atomic.AddInt32(&calls, 1)
		if n == 1 {
			return "```python\nimport urllib.request\nimport json\ndef run(payload: dict) -> dict:\n    return {'status': 'ok'}\ndef self_test() -> bool:\n    return True\n```", nil
		}
		return validVATCalculatorPy, nil
	}

	_, _, res, ok := buildAndTestSkillWithGenerator(
		context.Background(),
		skillsRoot,
		"skill:vat-calculator",
		"vat-calculator",
		"Calculate VAT",
		1,
		gen,
	)
	if !ok {
		t.Fatalf("expected safe repair turn to succeed, got %v", res)
	}
	if res["repaired"] != true || res["attempts"] != 2 {
		t.Fatalf("expected repaired=true attempts=2, got %v", res)
	}
}

func TestBuildAndTestSkill_ASTFilterCatchesRegexBypass(t *testing.T) {
	skillsRoot := t.TempDir()
	// Bypasses Layer 1 Go regex (no subprocess/os/eval/open), but imports forbidden sqlite3/urllib.request via AST
	gen := func(ctx context.Context, messages []services.Message) (string, error) {
		return "```python\nfrom urllib import request\nimport sqlite3\ndef run(payload: dict) -> dict:\n    return {'status': 'ok'}\ndef self_test() -> bool:\n    return True\n```", nil
	}

	_, _, res, ok := buildAndTestSkillWithGenerator(
		context.Background(),
		skillsRoot,
		"skill:ast-bypass",
		"ast-bypass",
		"Test AST filter",
		0,
		gen,
	)
	if ok || res["safety_passed"] != false {
		t.Fatalf("expected AST safety filter to block forbidden imports, got ok=%v res=%v", ok, res)
	}
	errStr, _ := res["error"].(string)
	if !strings.Contains(errStr, "AST safety filter") {
		t.Fatalf("expected AST safety filter error, got: %q", errStr)
	}
}

func TestBuildAndTestSkill_FailsClosedWithoutGenerator(t *testing.T) {
	_, _, res, ok := buildAndTestSkillWithGenerator(
		context.Background(),
		t.TempDir(),
		"skill:pdf-exporter",
		"pdf-exporter",
		"Export PDF",
		1,
		nil,
	)
	if ok || res["passed"] != false {
		t.Fatalf("expected fail-closed when generator is nil, got ok=%v res=%v", ok, res)
	}
}
