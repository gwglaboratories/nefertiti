package services

import (
	"context"
	"os"
	"path/filepath"
	"testing"
)

func writePairFixtures(t *testing.T, specRoot, hermesHome, slug string, toolsetsYAML string) {
	t.Helper()
	hiveDir := filepath.Join(specRoot, "hive")
	profDir := filepath.Join(hermesHome, "profiles", slug)
	if err := os.MkdirAll(hiveDir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(profDir, 0o755); err != nil {
		t.Fatal(err)
	}

	specYAML := "id: " + slug + "\nname: " + slug + "\nrole: DEVELOPER\nsystem_prompt: \"Test prompt\"\nrole_reminder: \"Test\"\nmetadata:\n  hermes_profile: " + slug + "\n"
	if err := os.WriteFile(filepath.Join(hiveDir, slug+".yaml"), []byte(specYAML), 0o644); err != nil {
		t.Fatal(err)
	}

	cfgYAML := "toolsets: " + toolsetsYAML + "\nplatform_toolsets:\n  api_server: " + toolsetsYAML + "\nhive_profile:\n  specialist_id: " + slug + "\n"
	if err := os.WriteFile(filepath.Join(profDir, "config.yaml"), []byte(cfgYAML), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(profDir, "SOUL.md"), []byte("# "+slug+"\nRole"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(profDir, "profile.yaml"), []byte("description: test\n"), 0o644); err != nil {
		t.Fatal(err)
	}
}

func TestParityAuditor_PassesOnCleanOneToOneParity(t *testing.T) {
	tmp := t.TempDir()
	specRoot := filepath.Join(tmp, "specialists")
	hermesHome := filepath.Join(tmp, "hermes")

	for _, slug := range []string{"mustapha", "jacques", "nefertiti", "andor", "cleo"} {
		writePairFixtures(t, specRoot, hermesHome, slug, "[]")
	}

	auditor := &ParityAuditor{
		RoutaSpecialistsDir: specRoot,
		HermesHome:          hermesHome,
	}
	rep := auditor.AuditParity(context.Background())
	if !rep.Passed {
		t.Fatalf("expected parity audit to pass, got %+v", rep)
	}
	if rep.PairedCount != 5 {
		t.Fatalf("expected 5 paired entries, got %d", rep.PairedCount)
	}
}

func TestParityAuditor_DetectsMissingOrphanedAndForbiddenToolsets(t *testing.T) {
	tmp := t.TempDir()
	specRoot := filepath.Join(tmp, "specialists")
	hermesHome := filepath.Join(tmp, "hermes")

	writePairFixtures(t, specRoot, hermesHome, "mustapha", "[computer_use]")
	// Specialist without Hermes profile
	if err := os.WriteFile(
		filepath.Join(specRoot, "hive", "missing-prof.yaml"),
		[]byte("id: missing-prof\nname: Missing\nrole: DEVELOPER\nsystem_prompt: x\nmetadata:\n  hermes_profile: missing-prof\n"),
		0o644,
	); err != nil {
		t.Fatal(err)
	}
	// Orphaned Hermes profile without Routa specialist
	if err := os.MkdirAll(filepath.Join(hermesHome, "profiles", "orphan-prof"), 0o755); err != nil {
		t.Fatal(err)
	}

	auditor := &ParityAuditor{
		RoutaSpecialistsDir: specRoot,
		HermesHome:          hermesHome,
	}
	rep := auditor.AuditParity(context.Background())
	if rep.Passed {
		t.Fatalf("expected parity audit to fail on drift & policy violation, got %+v", rep)
	}
	if len(rep.MissingHermesProfiles) != 1 || rep.MissingHermesProfiles[0] != "missing-prof" {
		t.Fatalf("expected missing-prof, got %v", rep.MissingHermesProfiles)
	}
	if len(rep.OrphanedHermesProfiles) != 1 || rep.OrphanedHermesProfiles[0] != "orphan-prof" {
		t.Fatalf("expected orphan-prof, got %v", rep.OrphanedHermesProfiles)
	}
	if len(rep.PolicyViolations) == 0 {
		t.Fatalf("expected policy violation for disallowed toolset computer_use")
	}
}

func TestParityAuditor_ValidateExpansionBlocksPathTraversal(t *testing.T) {
	tmp := t.TempDir()
	auditor := &ParityAuditor{
		RoutaSpecialistsDir: filepath.Join(tmp, "specialists"),
		HermesHome:          filepath.Join(tmp, "hermes"),
	}
	verdict := auditor.ValidateExpansion(ExpansionValidationRequest{
		Slug:           "billing-agent",
		SpecialistPath: "/etc/passwd",
		ProfileDir:     "/tmp/escape",
	})
	if verdict.Approved || len(verdict.Issues) == 0 {
		t.Fatalf("expected path traversal expansion to be rejected, got %+v", verdict)
	}
}
