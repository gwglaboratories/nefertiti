package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"agents/redundancy"
)

func TestDevFixExecutor_Integration_RestartsOnRecoverHTTP500AndVerifiesHealth(t *testing.T) {
	var restarted int32
	var hiveEvents []string
	var hiveMu sync.Mutex

	hiveSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hiveMu.Lock()
		hiveEvents = append(hiveEvents, r.URL.Path)
		hiveMu.Unlock()
		w.WriteHeader(http.StatusOK)
	}))
	defer hiveSrv.Close()

	// Target agent returns HTTP 500 on /recover; becomes healthy ONLY after systemd restart
	targetSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/recover":
			w.WriteHeader(http.StatusInternalServerError)
			_, _ = w.Write([]byte(`{"error":"internal deadlock"}`))
		case "/health":
			if atomic.LoadInt32(&restarted) > 0 {
				w.WriteHeader(http.StatusOK)
				_ = json.NewEncoder(w).Encode(map[string]string{"status": "healthy"})
			} else {
				w.WriteHeader(http.StatusServiceUnavailable)
				_ = json.NewEncoder(w).Encode(map[string]string{"status": "failed"})
			}
		}
	}))
	defer targetSrv.Close()

	exec := newDevFixExecutor(targetSrv.Client(), hiveSrv.URL)
	exec.pollInterval = 1 * time.Millisecond
	exec.sleepFn = func(time.Duration) {}
	exec.restartFn = func(unit string) (string, error) {
		if unit != "nefertiti-subagent-research.service" {
			t.Errorf("unexpected systemd unit: %s", unit)
		}
		atomic.AddInt32(&restarted, 1)
		return "restarted", nil
	}

	res := exec.Execute(DevFixRequest{
		FailedAgent: "research",
		Reason:      "deadlock on A2A stream",
		TargetURL:   targetSrv.URL,
	}, redundancy.StatusHealthy)

	if !res.TargetRecovered || res.Status != "fixed" {
		t.Fatalf("expected restart fallback to recover target after HTTP 500 /recover, got %+v", res)
	}
	if atomic.LoadInt32(&restarted) != 1 {
		t.Fatalf("expected exactly 1 systemd restart fallback, got %d", restarted)
	}
}

func TestDevFixExecutor_Integration_RestartsWhenPostRecoverHealthDegraded(t *testing.T) {
	var restarted int32

	targetSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/recover":
			// /recover claims 200 OK, yet /health still reports failed until restart
			w.WriteHeader(http.StatusOK)
		case "/health":
			w.WriteHeader(http.StatusOK)
			if atomic.LoadInt32(&restarted) > 0 {
				_ = json.NewEncoder(w).Encode(map[string]string{"status": "healthy"})
			} else {
				_ = json.NewEncoder(w).Encode(map[string]string{"status": "failed", "reason": "stuck worker"})
			}
		}
	}))
	defer targetSrv.Close()

	exec := newDevFixExecutor(targetSrv.Client(), "")
	exec.pollInterval = 1 * time.Millisecond
	exec.sleepFn = func(time.Duration) {}
	exec.restartFn = func(unit string) (string, error) {
		atomic.AddInt32(&restarted, 1)
		return "ok", nil
	}

	res := exec.Execute(DevFixRequest{
		FailedAgent: "infrastructure",
		Reason:      "worker hung",
		TargetURL:   targetSrv.URL,
	}, redundancy.StatusHealthy)

	if !res.TargetRecovered || atomic.LoadInt32(&restarted) != 1 {
		t.Fatalf("expected restart fallback when post-recover /health reported status=failed, got res=%+v restarts=%d", res, restarted)
	}
}

func TestDevFixExecutor_Integration_ExternalAgentHealthCheckedAndUnknownFailsClosed(t *testing.T) {
	var guardrailsHealthy int32
	var guardrailsRestarts int32

	guardrailsSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if atomic.LoadInt32(&guardrailsHealthy) > 0 {
			w.WriteHeader(http.StatusOK)
			_ = json.NewEncoder(w).Encode(map[string]string{"status": "ok"})
			return
		}
		w.WriteHeader(http.StatusServiceUnavailable)
		_ = json.NewEncoder(w).Encode(map[string]string{"status": "unhealthy"})
	}))
	defer guardrailsSrv.Close()

	downHermesSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusServiceUnavailable)
	}))
	defer downHermesSrv.Close()

	exec := newDevFixExecutor(guardrailsSrv.Client(), "")
	exec.plainClient = guardrailsSrv.Client()
	exec.pollInterval = 1 * time.Millisecond
	exec.sleepFn = func(time.Duration) {}
	exec.externalHealthFn = func(agent string) string {
		switch agent {
		case "guardrails":
			return guardrailsSrv.URL
		case "hermes":
			return downHermesSrv.URL
		default:
			return ""
		}
	}
	exec.restartFn = func(unit string) (string, error) {
		if unit == "nefertiti-guardrails.service" {
			atomic.AddInt32(&guardrailsRestarts, 1)
			atomic.StoreInt32(&guardrailsHealthy, 1)
		}
		return "ok", nil
	}

	// 1. guardrails initially 503 -> restarted -> turns 200 -> succeeds
	resGR := exec.Execute(DevFixRequest{FailedAgent: "guardrails", Reason: "503"}, redundancy.StatusHealthy)
	if !resGR.TargetRecovered || atomic.LoadInt32(&guardrailsRestarts) != 1 {
		t.Fatalf("expected guardrails external restart recovery to succeed, got %+v restarts=%d", resGR, guardrailsRestarts)
	}

	// 2. hermes down (503, no systemd unit) -> MUST fail closed (NOT blindly true!)
	resHermes := exec.Execute(DevFixRequest{FailedAgent: "hermes", Reason: "unreachable"}, redundancy.StatusHealthy)
	if resHermes.TargetRecovered || resHermes.Status != "failed" {
		t.Fatalf("expected unhealthy external hermes agent to fail closed, got %+v", resHermes)
	}

	// 3. unknown agent with empty target_url -> MUST fail closed
	resUnknown := exec.Execute(DevFixRequest{FailedAgent: "mystery_agent", Reason: "error"}, redundancy.StatusHealthy)
	if resUnknown.TargetRecovered || resUnknown.Status != "failed" {
		t.Fatalf("expected unknown agent without health endpoint to fail closed, got %+v", resUnknown)
	}
}
