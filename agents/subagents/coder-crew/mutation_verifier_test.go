package main

import (
	"context"
	"strings"
	"sync/atomic"
	"testing"

	"agents/subagents/coder-crew/services"
)

func TestMutationVerifier_FirstRecordWinsToLastRecordWins_Detected(t *testing.T) {
	// Strong self_test with duplicate keys asserts first record wins.
	sourceWithStrongTest := `
import json
import sys

def run(payload: dict) -> dict:
    records = (payload or {}).get("records", [])
    seen = {}
    for rec in records:
        key = rec["id"]
        if key not in seen:
            seen[key] = rec["value"]
    return {"status": "ok", "deduped": seen}

def self_test() -> bool:
    res = run({"records": [
        {"id": "A", "value": "first-A"},
        {"id": "B", "value": "only-B"},
        {"id": "A", "value": "second-A"},
    ]})
    assert res["status"] == "ok"
    assert res["deduped"]["A"] == "first-A"
    assert res["deduped"]["B"] == "only-B"
    return True

if __name__ == "__main__":
    if "--self-test" in sys.argv:
        ok = self_test()
        print(json.dumps({"self_test": ok}))
        sys.exit(0 if ok else 1)
`

	report, err := VerifyPythonCodeWithMutations(context.Background(), "dedup", sourceWithStrongTest, "", nil, 4)
	if err != nil {
		t.Fatalf("VerifyPythonCodeWithMutations failed: %v", err)
	}
	if !report.Passed {
		t.Fatalf("expected mutation verification to pass, got summary=%s", report.Summary)
	}
	if report.OriginalRun.ExitCode != 0 {
		t.Fatalf("expected original exit_code=0, got %d", report.OriginalRun.ExitCode)
	}
	if !strings.Contains(report.OriginalRun.Command, "python3 -I") || !strings.Contains(report.OriginalRun.Command, "--self-test") {
		t.Fatalf("expected runner command telemetry, got %q", report.OriginalRun.Command)
	}
	if report.OriginalRun.AssertionsCount < 3 {
		t.Fatalf("expected >=3 assertions counted, got %d", report.OriginalRun.AssertionsCount)
	}

	foundFirstWins := false
	for _, r := range report.Results {
		if r.Category == "first_record_wins_to_last_record_wins" {
			foundFirstWins = true
			if !r.Detected {
				t.Fatalf("expected first_record_wins mutant to be DETECTED, got explanation: %s", r.Explanation)
			}
			if r.MutantRun.ExitCode == 0 {
				t.Fatalf("expected non-zero exit code on broken copy, got 0")
			}
			if !strings.Contains(r.DetectingAssertion, "first-A") || !strings.Contains(r.DetectingAssertion, "assert ") {
				t.Fatalf("expected detecting_assertion to point to first-record-wins assert, got %q", r.DetectingAssertion)
			}
			if !strings.Contains(r.Explanation, "Defect DETECTED") || !strings.Contains(r.Explanation, "exit_code=") {
				t.Fatalf("expected explanation tied to assertion and runner telemetry, got %q", r.Explanation)
			}
		}
	}
	if !foundFirstWins {
		t.Fatalf("expected first_record_wins_to_last_record_wins mutant in results, got %+v", report.Results)
	}
}

func TestMutationVerifier_FirstRecordWinsToLastRecordWins_MissedByWeakTest(t *testing.T) {
	// Weak self_test has NO duplicate keys, so changing first-record-wins -> last-record-wins is MISSED.
	sourceWithWeakTest := `
import json
import sys

def run(payload: dict) -> dict:
    records = (payload or {}).get("records", [])
    seen = {}
    for rec in records:
        key = rec["id"]
        if key not in seen:
            seen[key] = rec["value"]
    return {"status": "ok", "deduped": seen}

def self_test() -> bool:
    res = run({"records": [
        {"id": "A", "value": "only-A"},
        {"id": "B", "value": "only-B"},
    ]})
    assert res["status"] == "ok"
    assert res["deduped"]["A"] == "only-A"
    return True

if __name__ == "__main__":
    if "--self-test" in sys.argv:
        ok = self_test()
        print(json.dumps({"self_test": ok}))
        sys.exit(0 if ok else 1)
`

	report, err := VerifyPythonCodeWithMutations(context.Background(), "dedup_weak", sourceWithWeakTest, "", nil, 4)
	if err != nil {
		t.Fatalf("VerifyPythonCodeWithMutations failed: %v", err)
	}
	if report.OriginalRun.ExitCode != 0 {
		t.Fatalf("expected original exit_code=0, got %d", report.OriginalRun.ExitCode)
	}
	if report.MutantsKilled != 0 || report.MutantsSurvived == 0 {
		t.Fatalf("expected weak test to miss first-record-wins mutant, got killed=%d survived=%d", report.MutantsKilled, report.MutantsSurvived)
	}
	if report.Passed {
		t.Fatalf("expected Passed=false when 0 mutants are killed")
	}
	if len(report.Results) == 0 || !strings.Contains(report.Results[0].Explanation, "Defect MISSED") {
		t.Fatalf("expected missed-defect explanation, got %+v", report.Results)
	}
}

func TestMutationVerifier_UnittestSuiteWithDirectRunnerTelemetry(t *testing.T) {
	src := `
def deduplicate_first_wins(records):
    out = {}
    for item in records:
        out.setdefault(item["id"], item["supplier"])
    return out
`
	tests := `
import unittest
from dedup_mod import deduplicate_first_wins

class DedupTests(unittest.TestCase):
    def test_unique_records(self):
        res = deduplicate_first_wins([{"id": 1, "supplier": "Alpha"}, {"id": 2, "supplier": "Beta"}])
        self.assertEqual(res[1], "Alpha")
        self.assertEqual(res[2], "Beta")

    def test_duplicate_key_first_record_wins(self):
        res = deduplicate_first_wins([
            {"id": 1, "supplier": "FirstCo"},
            {"id": 1, "supplier": "SecondCo"},
        ])
        self.assertEqual(res[1], "FirstCo")
`

	report, err := VerifyPythonCodeWithMutations(context.Background(), "dedup_mod", src, tests, nil, 4)
	if err != nil {
		t.Fatalf("VerifyPythonCodeWithMutations unittest mode failed: %v", err)
	}
	if !report.Passed {
		t.Fatalf("expected unittest mutation verification to pass, got %s", report.Summary)
	}
	if report.OriginalRun.TestsRun != 2 || report.OriginalRun.TestsPassed != 2 || report.OriginalRun.TestsFailed != 0 {
		t.Fatalf("expected runner counts 2/2 passed on original, got %+v", report.OriginalRun)
	}
	if !strings.Contains(report.OriginalRun.Command, "-m unittest -v test_dedup_mod.py") {
		t.Fatalf("expected unittest command captured, got %q", report.OriginalRun.Command)
	}
	if report.MutantsTested < 1 || report.MutantsKilled < 1 {
		t.Fatalf("expected at least 1 mutant killed, got %+v", report)
	}
	r0 := report.Results[0]
	if r0.Category != "first_record_wins_to_last_record_wins" {
		t.Fatalf("expected setdefault mutation first_record_wins_to_last_record_wins, got %s", r0.Category)
	}
	if !r0.Detected || r0.MutantRun.ExitCode == 0 || r0.MutantRun.TestsRun != 2 || r0.MutantRun.TestsFailed != 1 {
		t.Fatalf("expected mutant to fail 1 of 2 tests with non-zero exit, got %+v", r0.MutantRun)
	}
	if !strings.Contains(r0.DetectingAssertion, `self.assertEqual(res[1], "FirstCo")`) {
		t.Fatalf("expected detecting_assertion to cite exact unittest assertion, got %q", r0.DetectingAssertion)
	}
}

func TestBuildAndTestSkill_RepairTurnStrengthensWeakSelfTestThatMissesMutants(t *testing.T) {
	skillsRoot := t.TempDir()
	var calls int32

	weakSkillPy := "```python\n" + `import json
import sys

def run(payload: dict) -> dict:
    records = (payload or {}).get("records", [])
    seen = {}
    for rec in records:
        if rec["id"] not in seen:
            seen[rec["id"]] = rec["val"]
    return {"status": "ok", "capability": "skill:dedup", "slug": "dedup", "items": seen}

def self_test() -> bool:
    # Weak test: no duplicate keys -> misses first-record-wins mutation!
    res = run({"records": [{"id": "k1", "val": "v1"}]})
    assert res["status"] == "ok"
    return True

if __name__ == "__main__":
    if "--self-test" in sys.argv:
        ok = self_test()
        print(json.dumps({"self_test": ok, "slug": "dedup"}))
        sys.exit(0 if ok else 1)
` + "```"

	strongSkillPy := "```python\n" + `import json
import sys

def run(payload: dict) -> dict:
    records = (payload or {}).get("records", [])
    seen = {}
    for rec in records:
        if rec["id"] not in seen:
            seen[rec["id"]] = rec["val"]
    return {"status": "ok", "capability": "skill:dedup", "slug": "dedup", "items": seen}

def self_test() -> bool:
    res = run({"records": [{"id": "k1", "val": "first"}, {"id": "k1", "val": "second"}]})
    assert res["status"] == "ok"
    assert res["items"]["k1"] == "first"
    return True

if __name__ == "__main__":
    if "--self-test" in sys.argv:
        ok = self_test()
        print(json.dumps({"self_test": ok, "slug": "dedup"}))
        sys.exit(0 if ok else 1)
` + "```"

	gen := func(ctx context.Context, messages []services.Message) (string, error) {
		n := atomic.AddInt32(&calls, 1)
		if n == 1 {
			return weakSkillPy, nil
		}
		lastPrompt := messages[len(messages)-1].Content
		if !strings.Contains(lastPrompt, "Defect MISSED") {
			t.Errorf("expected repair turn feedback to cite missed defect, got: %s", lastPrompt)
		}
		return strongSkillPy, nil
	}

	_, _, res, ok := buildAndTestSkillWithGenerator(
		context.Background(),
		skillsRoot,
		"skill:dedup",
		"dedup",
		"Deduplicate records keeping first record wins",
		1,
		gen,
	)
	if !ok {
		t.Fatalf("expected repair turn to strengthen self_test and succeed, got %v", res)
	}
	if res["attempts"] != 2 || res["repaired"] != true {
		t.Fatalf("expected attempts=2 and repaired=true, got %v", res)
	}
	if _, hasTelemetry := res["test_telemetry"]; !hasTelemetry {
		t.Fatalf("expected test_telemetry in result, got %v", res)
	}
	if _, hasMut := res["mutation_verification"]; !hasMut {
		t.Fatalf("expected mutation_verification in result, got %v", res)
	}
}
