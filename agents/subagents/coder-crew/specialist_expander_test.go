package main

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestExpandHiveSpecialistAndProfile_SuccessWithIntegrityGate(t *testing.T) {
	tmp := t.TempDir()
	specRoot := filepath.Join(tmp, "specialists")
	hermesHome := filepath.Join(tmp, "hermes")

	gateCalled := false
	gateServer := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/expansion/validate" {
			http.NotFound(w, r)
			return
		}
		gateCalled = true
		var body map[string]string
		_ = json.NewDecoder(r.Body).Decode(&body)
		if body["slug"] != "billing-analyst" {
			t.Errorf("unexpected slug sent to gate: %q", body["slug"])
		}
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(map[string]interface{}{
			"approved": true,
			"slug":     body["slug"],
		})
	}))
	defer gateServer.Close()

	res := ExpandHiveSpecialistAndProfile(
		context.Background(),
		SpecialistExpansionRequest{
			Slug:            "specialist:billing-analyst",
			SpecialistTitle: "Billing Analyst Agent",
			Role:            "DEVELOPER",
			Description:     "Reconciles subscriptions and invoice anomalies.",
		},
		ExpansionPaths{
			RoutaSpecialistsDir: specRoot,
			HermesHome:          hermesHome,
			HiveMonitorURL:      gateServer.URL,
			HTTPClient:          gateServer.Client(),
		},
	)

	if !res.Approved || res.RolledBack {
		t.Fatalf("expected approved expansion, got %+v", res)
	}
	if !gateCalled {
		t.Fatalf("expected Hive Integrity validation gate to be invoked")
	}

	specBytes, err := os.ReadFile(res.SpecialistPath)
	if err != nil {
		t.Fatalf("missing specialist YAML: %v", err)
	}
	if !strings.Contains(string(specBytes), "hermes_profile: billing-analyst") {
		t.Fatalf("specialist YAML missing hermes_profile pairing:\n%s", string(specBytes))
	}

	cfgBytes, err := os.ReadFile(res.HermesConfigPath)
	if err != nil {
		t.Fatalf("missing hermes config.yaml: %v", err)
	}
	if !strings.Contains(string(cfgBytes), "specialist_id: billing-analyst") {
		t.Fatalf("hermes config.yaml missing specialist_id pairing:\n%s", string(cfgBytes))
	}
	if _, err := os.Stat(res.HermesSoulPath); err != nil {
		t.Fatalf("missing SOUL.md: %v", err)
	}
}

func TestExpandHiveSpecialistAndProfile_RollsBackOnIntegrityRejection(t *testing.T) {
	tmp := t.TempDir()
	specRoot := filepath.Join(tmp, "specialists")
	hermesHome := filepath.Join(tmp, "hermes")

	rejectGate := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(http.StatusUnprocessableEntity)
		_ = json.NewEncoder(w).Encode(map[string]interface{}{
			"approved": false,
			"issues":   []string{"policy check failed"},
		})
	}))
	defer rejectGate.Close()

	res := ExpandHiveSpecialistAndProfile(
		context.Background(),
		SpecialistExpansionRequest{
			Slug: "rogue-agent",
		},
		ExpansionPaths{
			RoutaSpecialistsDir: specRoot,
			HermesHome:          hermesHome,
			HiveMonitorURL:      rejectGate.URL,
			HTTPClient:          rejectGate.Client(),
		},
	)

	if res.Approved || !res.RolledBack {
		t.Fatalf("expected rejected + rolled back expansion, got %+v", res)
	}
	if _, err := os.Stat(res.SpecialistPath); !os.IsNotExist(err) {
		t.Fatalf("expected specialist YAML to be rolled back, still exists: %s", res.SpecialistPath)
	}
	if _, err := os.Stat(res.HermesProfileDir); !os.IsNotExist(err) {
		t.Fatalf("expected Hermes profile dir to be rolled back, still exists: %s", res.HermesProfileDir)
	}
}

func TestExpandHiveSpecialistAndProfile_RejectsReservedAndForbiddenToolsets(t *testing.T) {
	tmp := t.TempDir()
	paths := ExpansionPaths{
		RoutaSpecialistsDir: filepath.Join(tmp, "specialists"),
		HermesHome:          filepath.Join(tmp, "hermes"),
		SkipIntegrityGate:   true,
	}

	r1 := ExpandHiveSpecialistAndProfile(context.Background(), SpecialistExpansionRequest{Slug: "default"}, paths)
	if r1.Approved || r1.Error == "" {
		t.Fatalf("expected reserved slug 'default' to be rejected, got %+v", r1)
	}

	r2 := ExpandHiveSpecialistAndProfile(context.Background(), SpecialistExpansionRequest{
		Slug:     "custom-ops",
		Toolsets: []string{"computer_use"},
	}, paths)
	if r2.Approved || !strings.Contains(r2.Error, "disallowed") {
		t.Fatalf("expected forbidden toolset to be rejected, got %+v", r2)
	}
}
