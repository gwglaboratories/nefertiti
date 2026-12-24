//! Pluggable Agentic Framework Orchestration Layer (`AgentOrchestrator` trait).
//!
//! Isolates Tier 3 background task execution behind a modular provider interface so
//! Hermes / Routa can be swapped for alternative agentic backends (OpenCode, OpenClaw,
//! CrewAI, etc.) with zero frontend changes and minimal backend glue code.

use std::future::Future;
use std::pin::Pin;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use crate::deliverables_email::DeliverableItem;

/// Normalized request passed to any `AgentOrchestrator` implementation.
#[derive(Debug, Clone)]
pub struct OrchestrationRequest {
    pub prompt: String,
    pub user_name: String,
    pub framework: String,
    pub history: Vec<Value>,
    pub max_retries: u32,
    pub project_name: Option<String>,
    pub project_id: Option<String>,
    /// Privacy/visibility mode for Kanban tracking: `"live"` (obfuscated) or `"debug"` (developer visibility).
    pub mode: String,
    /// Per-user isolated workspace directory path for sandboxed file/code execution.
    pub workspace_path: String,
    /// Strict zero-retention ephemeral mode (Paid Tier PQ bridge): disables server DB/Kanban/Vault persistence and prompt logging.
    pub ephemeral: bool,
    /// Optional approved Coordinator/Session plan ID from POST /api/v1/t3/plan.
    pub plan_id: Option<String>,
    /// Optional pre-approved atomic Kanban cards from Coordinator/Session planning mode.
    pub approved_cards: Option<Vec<Value>>,
}

/// Structured output returned when an orchestrated task completes successfully.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrchestrationResult {
    pub response: String,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub task_workspace: Option<String>,
    #[serde(default)]
    pub deliverables: Vec<DeliverableItem>,
}

/// Normalized outcome returned by any `AgentOrchestrator` implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrchestrationOutcome {
    /// Execution succeeded and passed downstream safety/guardrails checks.
    Completed(OrchestrationResult),
    /// Framework executed and explicitly reported a task failure (must NOT silently fall back).
    Failed(String),
    /// Hive activity is paused due to an active integrity/security remediation (HTTP 503).
    Paused(String),
    /// Orchestration endpoint unreachable or returned an unexpected transport error (caller may fall back).
    Unavailable(String),
}

/// Modular provider adapter trait for pluggable agentic execution frameworks.
pub trait AgentOrchestrator: Send + Sync {
    /// Human-readable identifier of the active orchestrator backend.
    fn name(&self) -> &'static str;

    /// Execute a delegated Tier 3 task under the normalized request/outcome contract.
    fn execute<'a>(
        &'a self,
        req: &'a OrchestrationRequest,
    ) -> Pin<Box<dyn Future<Output = OrchestrationOutcome> + Send + 'a>>;
}

/// Default production orchestrator backed by Routa Engine T3 Gateway (`:3211`) -> Hermes / Go A2A mesh.
pub struct RoutaHermesOrchestrator {
    http_client: reqwest::Client,
    routa_t3_url: String,
}

impl RoutaHermesOrchestrator {
    pub fn new(http_client: reqwest::Client, routa_t3_url: String) -> Self {
        Self {
            http_client,
            routa_t3_url,
        }
    }

    pub fn from_env(http_client: reqwest::Client) -> Self {
        let routa_t3_url = std::env::var("ROUTA_ENGINE_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:3211/api/v1/t3/execute".to_string());
        Self::new(http_client, routa_t3_url)
    }
}

impl AgentOrchestrator for RoutaHermesOrchestrator {
    fn name(&self) -> &'static str {
        "routa-hermes"
    }

    fn execute<'a>(
        &'a self,
        req: &'a OrchestrationRequest,
    ) -> Pin<Box<dyn Future<Output = OrchestrationOutcome> + Send + 'a>> {
        Box::pin(async move {
            let mode = if req.mode.eq_ignore_ascii_case("debug") {
                "debug"
            } else {
                "live"
            };
            let mut payload = json!({
                "prompt": req.prompt,
                "user_name": req.user_name,
                "framework": req.framework,
                "history": req.history,
                "max_retries": req.max_retries,
                "project_name": req.project_name,
                "project_id": req.project_id,
                "mode": mode,
                "workspace_path": req.workspace_path,
                "ephemeral": req.ephemeral,
            });
            if let Some(obj) = payload.as_object_mut() {
                if let Some(pid) = &req.plan_id {
                    obj.insert("plan_id".to_string(), json!(pid));
                }
                if let Some(cards) = &req.approved_cards {
                    obj.insert("approved_cards".to_string(), json!(cards));
                }
            }

            if req.ephemeral {
                tracing::info!(
                    "🚀 [Orchestrator:{}] Delegating ephemeral T3 task to {} (mode={}, zero_retention=true)",
                    self.name(),
                    self.routa_t3_url,
                    mode
                );
            } else {
                tracing::info!(
                    "🚀 [Orchestrator:{}] Delegating T3 task to {} (mode={}, project={:?})",
                    self.name(),
                    self.routa_t3_url,
                    mode,
                    req.project_name
                );
            }

            match self.http_client.post(&self.routa_t3_url).json(&payload).send().await {
                Ok(resp) if resp.status().is_success() => {
                    match resp.json::<Value>().await {
                        Ok(res_json) => parse_routa_execution_json(&res_json),
                        Err(e) => OrchestrationOutcome::Unavailable(format!(
                            "Invalid JSON from Routa Engine: {}",
                            e
                        )),
                    }
                }
                Ok(resp) if resp.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE => {
                    let detail = resp
                        .json::<Value>()
                        .await
                        .ok()
                        .and_then(|v| v.get("detail").and_then(|d| d.as_str()).map(|s| s.to_string()))
                        .unwrap_or_else(|| {
                            "Hive activity is currently paused due to an active integrity/security remediation."
                                .to_string()
                        });
                    OrchestrationOutcome::Paused(detail)
                }
                Ok(resp) => OrchestrationOutcome::Unavailable(format!(
                    "Routa Engine returned HTTP {}",
                    resp.status()
                )),
                Err(e) => OrchestrationOutcome::Unavailable(format!(
                    "Routa Engine unreachable at {}: {}",
                    self.routa_t3_url, e
                )),
            }
        })
    }
}

/// Parses a Routa `T3ExecutionResponse` JSON object into a normalized `OrchestrationOutcome`.
pub(crate) fn parse_routa_execution_json(res_json: &Value) -> OrchestrationOutcome {
    let t3_status = res_json
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("COMPLETED");
    let resp_text = res_json
        .get("final_response")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    if t3_status.eq_ignore_ascii_case("FAILED") {
        return OrchestrationOutcome::Failed(resp_text);
    }
    if resp_text.is_empty() {
        return OrchestrationOutcome::Unavailable(
            "Routa returned empty final_response".to_string(),
        );
    }

    let task_id = res_json
        .get("task_id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let task_workspace = res_json
        .get("task_workspace")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let deliverables: Vec<DeliverableItem> = res_json
        .get("deliverables")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    OrchestrationOutcome::Completed(OrchestrationResult {
        response: resp_text,
        task_id,
        task_workspace,
        deliverables,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    struct MockOrchestrator {
        outcome: OrchestrationOutcome,
    }

    impl AgentOrchestrator for MockOrchestrator {
        fn name(&self) -> &'static str {
            "mock-orchestrator"
        }

        fn execute<'a>(
            &'a self,
            _req: &'a OrchestrationRequest,
        ) -> Pin<Box<dyn Future<Output = OrchestrationOutcome> + Send + 'a>> {
            let out = self.outcome.clone();
            Box::pin(async move { out })
        }
    }

    #[tokio::test]
    async fn test_pluggable_orchestrator_trait_dispatch() {
        let req = OrchestrationRequest {
            prompt: "Audit mTLS config".to_string(),
            user_name: "tester".to_string(),
            framework: "hermes".to_string(),
            history: vec![],
            max_retries: 3,
            project_name: None,
            project_id: None,
            mode: "debug".to_string(),
            workspace_path: "/tmp/test-ws".to_string(),
            ephemeral: false,
            plan_id: None,
            approved_cards: None,
        };

        let expected = OrchestrationResult {
            response: "Done".to_string(),
            task_id: Some("task-123".to_string()),
            task_workspace: Some("/tmp/test-ws/t3-task-123".to_string()),
            deliverables: vec![],
        };
        let ok_orch: Arc<dyn AgentOrchestrator> = Arc::new(MockOrchestrator {
            outcome: OrchestrationOutcome::Completed(expected.clone()),
        });
        assert_eq!(ok_orch.name(), "mock-orchestrator");
        assert_eq!(
            ok_orch.execute(&req).await,
            OrchestrationOutcome::Completed(expected)
        );

        let paused_orch: Arc<dyn AgentOrchestrator> = Arc::new(MockOrchestrator {
            outcome: OrchestrationOutcome::Paused("HIVE_PAUSED".to_string()),
        });
        assert_eq!(
            paused_orch.execute(&req).await,
            OrchestrationOutcome::Paused("HIVE_PAUSED".to_string())
        );
    }

    #[test]
    fn test_parse_routa_execution_json_with_deliverables() {
        let payload = json!({
            "task_id": "abc1234567890000",
            "status": "COMPLETED",
            "final_response": "Generated report.pdf",
            "task_workspace": "/tmp/ws/t3-abc123456789",
            "deliverables": [
                {
                    "name": "report.pdf",
                    "file_type": "application/pdf",
                    "local_path": "/tmp/ws/t3-abc123456789/report.pdf",
                    "size_bytes": 4096,
                    "description": "Quarterly report"
                }
            ]
        });
        match parse_routa_execution_json(&payload) {
            OrchestrationOutcome::Completed(res) => {
                assert_eq!(res.response, "Generated report.pdf");
                assert_eq!(res.task_id.as_deref(), Some("abc1234567890000"));
                assert_eq!(res.task_workspace.as_deref(), Some("/tmp/ws/t3-abc123456789"));
                assert_eq!(res.deliverables.len(), 1);
                assert_eq!(res.deliverables[0].name, "report.pdf");
                assert_eq!(res.deliverables[0].size_bytes, Some(4096));
            }
            other => panic!("Expected Completed, got {:?}", other),
        }
    }
}
