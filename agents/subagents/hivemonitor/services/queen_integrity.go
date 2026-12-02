package services

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net/http"
	"strings"
	"sync"
	"time"

	"agents/redundancy"
)

// QueenIntegritySnapshot captures the latest audited health state of the Queen (Coordinator).
type QueenIntegritySnapshot struct {
	TargetURL           string    `json:"target_url"`
	Status              string    `json:"status"` // healthy | degraded | failed | unknown
	Healthy             bool      `json:"healthy"`
	EscalationLevel     string    `json:"escalation_level,omitempty"`
	ConsecutiveFailures int       `json:"consecutive_failures"`
	FailureThreshold    int       `json:"failure_threshold"`
	LastChecked         time.Time `json:"last_checked,omitempty"`
	LastHealthy         time.Time `json:"last_healthy,omitempty"`
	LastError           string    `json:"last_error,omitempty"`
	RecoveryAttempts    int       `json:"recovery_attempts"`
	LastRecoveryAt      time.Time `json:"last_recovery_at,omitempty"`
	PausedHive          bool      `json:"paused_hive"`
}

// QueenRecoveryFunc is invoked when Queen fails integrity checks beyond the threshold.
type QueenRecoveryFunc func(ctx context.Context, reason string) error

// QueenIntegrityWatcher continuously audits Queen (Coordinator) integrity per readme.md:
// "Hive Integrity Monitor: Continuous Real-Time System Audit including queen integrity".
type QueenIntegrityWatcher struct {
	mu               sync.RWMutex
	coordURL         string
	client           *http.Client
	engine           *redundancy.HiveMonitor
	failureThreshold int
	recoveryCooldown time.Duration
	onRecover        QueenRecoveryFunc
	onIncident       func(redundancy.Incident)

	status              string
	healthy             bool
	escalationLevel     string
	consecutiveFailures int
	lastChecked         time.Time
	lastHealthy         time.Time
	lastError           string
	recoveryAttempts    int
	lastRecoveryAt      time.Time
	pausedHive          bool
}

// NewQueenIntegrityWatcher creates a watcher targeting Coordinator's /redundancy/status endpoint.
func NewQueenIntegrityWatcher(
	coordURL string,
	client *http.Client,
	engine *redundancy.HiveMonitor,
	failureThreshold int,
	recoveryCooldown time.Duration,
	onRecover QueenRecoveryFunc,
	onIncident func(redundancy.Incident),
) *QueenIntegrityWatcher {
	if failureThreshold <= 0 {
		failureThreshold = 3
	}
	if recoveryCooldown <= 0 {
		recoveryCooldown = 60 * time.Second
	}
	if client == nil {
		client = &http.Client{Timeout: 5 * time.Second}
	}
	return &QueenIntegrityWatcher{
		coordURL:         strings.TrimRight(strings.TrimSpace(coordURL), "/"),
		client:           client,
		engine:           engine,
		failureThreshold: failureThreshold,
		recoveryCooldown: recoveryCooldown,
		onRecover:        onRecover,
		onIncident:       onIncident,
		status:           "unknown",
		healthy:          true,
	}
}

// Snapshot returns a thread-safe copy of the latest Queen integrity telemetry.
func (w *QueenIntegrityWatcher) Snapshot() QueenIntegritySnapshot {
	w.mu.RLock()
	defer w.mu.RUnlock()
	return QueenIntegritySnapshot{
		TargetURL:           w.coordURL,
		Status:              w.status,
		Healthy:             w.healthy,
		EscalationLevel:     w.escalationLevel,
		ConsecutiveFailures: w.consecutiveFailures,
		FailureThreshold:    w.failureThreshold,
		LastChecked:         w.lastChecked,
		LastHealthy:         w.lastHealthy,
		LastError:           w.lastError,
		RecoveryAttempts:    w.recoveryAttempts,
		LastRecoveryAt:      w.lastRecoveryAt,
		PausedHive:          w.pausedHive,
	}
}

// ProbeOnce runs a single live integrity check against Queen (Coordinator).
func (w *QueenIntegrityWatcher) ProbeOnce(ctx context.Context) QueenIntegritySnapshot {
	probeURL := w.coordURL + "/redundancy/status"
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, probeURL, nil)
	if err != nil {
		return w.recordFailure(ctx, fmt.Sprintf("invalid queen probe URL %q: %v", probeURL, err))
	}

	resp, err := w.client.Do(req)
	if err != nil {
		return w.recordFailure(ctx, fmt.Sprintf("queen unreachable at %s: %v", probeURL, err))
	}
	defer resp.Body.Close()

	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return w.recordFailure(ctx, fmt.Sprintf("failed reading queen status response: %v", err))
	}

	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return w.recordFailure(ctx, fmt.Sprintf("queen returned HTTP %d: %s", resp.StatusCode, strings.TrimSpace(string(body))))
	}

	var parsed struct {
		EscalationLevel   string `json:"escalation_level"`
		HiveMonitorStatus string `json:"hive_monitor_status"`
	}
	if err := json.Unmarshal(body, &parsed); err != nil {
		return w.recordFailure(ctx, fmt.Sprintf("queen returned invalid JSON payload: %v", err))
	}
	if parsed.EscalationLevel == "" && parsed.HiveMonitorStatus == "" {
		return w.recordFailure(ctx, "queen status payload missing required integrity fields")
	}

	return w.recordSuccess(parsed.EscalationLevel)
}

func (w *QueenIntegrityWatcher) recordSuccess(escalationLevel string) QueenIntegritySnapshot {
	now := time.Now()

	w.mu.Lock()
	wasFailed := w.status == "failed"
	wasPausedByUs := w.pausedHive
	w.status = "healthy"
	w.healthy = true
	w.escalationLevel = escalationLevel
	w.consecutiveFailures = 0
	w.lastChecked = now
	w.lastHealthy = now
	w.lastError = ""
	w.pausedHive = false
	engine := w.engine
	onInc := w.onIncident
	w.mu.Unlock()

	if wasPausedByUs && engine != nil {
		ps := engine.GetPauseState()
		if ps.Paused && ps.FailedAgent == string(redundancy.RoleQueen) {
			engine.ResumeHive(redundancy.RoleHiveMonitor, "Queen integrity verified healthy by Hive Integrity Monitor.")
			log.Printf("HiveMonitor Queen Integrity: Queen restored and verified healthy; Hive resumed.")
		}
	}

	if wasFailed && onInc != nil {
		onInc(redundancy.Incident{
			ID:          fmt.Sprintf("inc-queen-recovered-%d", now.UnixNano()),
			Severity:    "INFO",
			Escalation:  redundancy.EscalationLevelNone,
			Target:      redundancy.RoleQueen,
			Description: "Queen (Coordinator) integrity restored and verified healthy by Hive Integrity Monitor.",
			DetectedBy:  redundancy.RoleHiveMonitor,
			ResolvedBy:  redundancy.RoleHiveMonitor,
			Timestamp:   now,
			Resolved:    true,
			Resolution:  "queen_integrity_verified",
		})
	}

	return w.Snapshot()
}

func (w *QueenIntegrityWatcher) recordFailure(ctx context.Context, reason string) QueenIntegritySnapshot {
	now := time.Now()

	w.mu.Lock()
	w.consecutiveFailures++
	w.lastChecked = now
	w.lastError = reason
	failures := w.consecutiveFailures
	threshold := w.failureThreshold

	shouldTriggerPause := false
	shouldAttemptRecovery := false

	if failures >= threshold {
		w.status = "failed"
		w.healthy = false
		if !w.pausedHive {
			w.pausedHive = true
			shouldTriggerPause = true
		}
		if w.onRecover != nil && (w.lastRecoveryAt.IsZero() || now.Sub(w.lastRecoveryAt) >= w.recoveryCooldown) {
			w.lastRecoveryAt = now
			w.recoveryAttempts++
			shouldAttemptRecovery = true
		}
	} else {
		w.status = "degraded"
		w.healthy = false
	}

	engine := w.engine
	onRecover := w.onRecover
	onInc := w.onIncident
	w.mu.Unlock()

	log.Printf("HiveMonitor Queen Integrity: probe failed (%d/%d): %s", failures, threshold, reason)

	if shouldTriggerPause {
		if engine != nil {
			engine.PauseHive(redundancy.RoleHiveMonitor, string(redundancy.RoleQueen), fmt.Sprintf("Queen integrity failure (%d consecutive probes): %s", failures, reason))
		}
		if onInc != nil {
			onInc(redundancy.Incident{
				ID:          fmt.Sprintf("inc-queen-integrity-%d", now.UnixNano()),
				Severity:    "CRITICAL",
				Escalation:  redundancy.EscalationLevelQueenTakeover,
				Target:      redundancy.RoleQueen,
				Description: fmt.Sprintf("Hive Integrity Monitor detected Queen (Coordinator) integrity failure: %s", reason),
				DetectedBy:  redundancy.RoleHiveMonitor,
				Timestamp:   now,
				Resolved:    false,
			})
		}
	}

	if shouldAttemptRecovery && onRecover != nil {
		log.Printf("HiveMonitor Queen Integrity: Attempting controlled Queen recovery...")
		if err := onRecover(ctx, reason); err != nil {
			log.Printf("HiveMonitor Queen Integrity: Controlled Queen recovery failed: %v", err)
		} else {
			log.Printf("HiveMonitor Queen Integrity: Controlled Queen recovery command completed.")
		}
	}

	return w.Snapshot()
}

// Start launches the continuous Queen integrity audit loop until ctx is cancelled.
func (w *QueenIntegrityWatcher) Start(ctx context.Context, interval time.Duration) {
	if interval <= 0 {
		interval = 10 * time.Second
	}
	go func() {
		// Run an initial check immediately so /health and /queen/integrity are populated on boot.
		w.ProbeOnce(ctx)

		ticker := time.NewTicker(interval)
		defer ticker.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-ticker.C:
				w.ProbeOnce(ctx)
			}
		}
	}()
}
