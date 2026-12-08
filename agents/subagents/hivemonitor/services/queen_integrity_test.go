package services

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"sync/atomic"
	"testing"
	"time"

	"agents/redundancy"
)

func TestQueenIntegrityWatcher_HealthyProbe(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/redundancy/status" {
			http.NotFound(w, r)
			return
		}
		_ = json.NewEncoder(w).Encode(map[string]any{
			"escalation_level":    "NORMAL",
			"hive_monitor_status": "healthy",
		})
	}))
	defer srv.Close()

	engine := redundancy.NewHiveMonitor(nil)
	watcher := NewQueenIntegrityWatcher(srv.URL, srv.Client(), engine, 3, 5*time.Second, nil, nil)

	snap := watcher.ProbeOnce(context.Background())
	if !snap.Healthy || snap.Status != "healthy" {
		t.Fatalf("expected healthy queen snapshot, got %+v", snap)
	}
	if snap.EscalationLevel != "NORMAL" {
		t.Fatalf("expected escalation_level NORMAL, got %q", snap.EscalationLevel)
	}
	if engine.IsPaused() {
		t.Fatalf("hive should not be paused on healthy probe")
	}
}

func TestQueenIntegrityWatcher_ThresholdPauseRecoverAndResume(t *testing.T) {
	var healthy atomic.Bool
	var recoverCalls atomic.Int32
	var incidentCount atomic.Int32

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if !healthy.Load() {
			http.Error(w, "coordinator unavailable", http.StatusServiceUnavailable)
			return
		}
		_ = json.NewEncoder(w).Encode(map[string]any{
			"escalation_level":    "NORMAL",
			"hive_monitor_status": "healthy",
		})
	}))
	defer srv.Close()

	engine := redundancy.NewHiveMonitor(nil)
	watcher := NewQueenIntegrityWatcher(
		srv.URL,
		srv.Client(),
		engine,
		3,
		10*time.Second,
		func(ctx context.Context, reason string) error {
			recoverCalls.Add(1)
			return nil
		},
		func(inc redundancy.Incident) {
			incidentCount.Add(1)
		},
	)

	ctx := context.Background()

	// Probe 1 & 2: degraded only, no Hive pause or recovery yet
	for i := 1; i <= 2; i++ {
		snap := watcher.ProbeOnce(ctx)
		if snap.Status != "degraded" || snap.ConsecutiveFailures != i {
			t.Fatalf("probe %d: expected degraded with %d failures, got %+v", i, i, snap)
		}
		if engine.IsPaused() {
			t.Fatalf("probe %d: should not pause before threshold", i)
		}
		if recoverCalls.Load() != 0 {
			t.Fatalf("probe %d: should not invoke recovery before threshold", i)
		}
	}

	// Probe 3: hits threshold -> failed, Hive paused, recovery invoked once
	snap := watcher.ProbeOnce(ctx)
	if snap.Status != "failed" || snap.Healthy || !snap.PausedHive {
		t.Fatalf("probe 3: expected failed+paused, got %+v", snap)
	}
	if !engine.IsPaused() {
		t.Fatalf("probe 3: expected Hive to be paused")
	}
	if engine.GetPauseState().FailedAgent != string(redundancy.RoleQueen) {
		t.Fatalf("expected FailedAgent=%s, got %s", redundancy.RoleQueen, engine.GetPauseState().FailedAgent)
	}
	if recoverCalls.Load() != 1 {
		t.Fatalf("expected 1 recovery attempt, got %d", recoverCalls.Load())
	}

	// Probe 4 while still failing within cooldown -> should NOT re-trigger recovery
	_ = watcher.ProbeOnce(ctx)
	if recoverCalls.Load() != 1 {
		t.Fatalf("expected recovery cooldown to prevent second attempt, got %d", recoverCalls.Load())
	}

	// Queen comes back healthy -> Hive auto-resumed
	healthy.Store(true)
	snap = watcher.ProbeOnce(ctx)
	if !snap.Healthy || snap.Status != "healthy" || snap.PausedHive {
		t.Fatalf("expected restored healthy snapshot, got %+v", snap)
	}
	if engine.IsPaused() {
		t.Fatalf("expected Hive to auto-resume after Queen integrity restored")
	}
	if incidentCount.Load() < 2 {
		t.Fatalf("expected failure + recovery incidents, got %d", incidentCount.Load())
	}
}

func TestQueenIntegrityWatcher_DoesNotResumeUnrelatedPause(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		_ = json.NewEncoder(w).Encode(map[string]any{
			"escalation_level":    "NORMAL",
			"hive_monitor_status": "healthy",
		})
	}))
	defer srv.Close()

	engine := redundancy.NewHiveMonitor(nil)
	engine.PauseHive(redundancy.RoleQueen, "security_monitor", "active security incident")

	watcher := NewQueenIntegrityWatcher(srv.URL, srv.Client(), engine, 2, time.Second, nil, nil)
	snap := watcher.ProbeOnce(context.Background())
	if !snap.Healthy {
		t.Fatalf("expected healthy probe")
	}
	if !engine.IsPaused() {
		t.Fatalf("watcher must NOT resume a Hive pause owned by another incident")
	}
}

func TestQueenIntegrityWatcher_RejectsCorruptPayload(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		_, _ = w.Write([]byte(`{"unexpected": true}`))
	}))
	defer srv.Close()

	engine := redundancy.NewHiveMonitor(nil)
	watcher := NewQueenIntegrityWatcher(srv.URL, srv.Client(), engine, 1, time.Second, nil, nil)
	snap := watcher.ProbeOnce(context.Background())
	if snap.Healthy || snap.Status != "failed" {
		t.Fatalf("expected corrupt payload to fail Queen integrity check, got %+v", snap)
	}
}
