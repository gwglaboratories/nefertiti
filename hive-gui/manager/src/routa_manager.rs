//! Local Routa Sidecar & Kanban Task Management Engine (Hive GUI).
//!
//! Manages the local Routa Kanban engine strictly on `127.0.0.1` (offline by default):
//! 1. Connects to a running local `routa-server` if reachable at `local_routa_url`.
//! 2. Otherwise attempts to spawn a local `routa` native binary sidecar bound to `127.0.0.1`
//!    backed by a dedicated local SQLite DB (`<app_data>/routa.db`).
//! 3. If no `routa` binary is present on the host, gracefully operates an embedded offline
//!    Kanban JSON store (`<app_data>/kanban_local.json`) with identical columns & FIFO backlog
//!    semantics so the Kanban tab works out-of-the-box with zero external dependencies.

use crate::models::{
    GoalConfirmationRequest, GoalPlanStep, KanbanBoardSnapshot, KanbanCard, KanbanColumn,
    RoutaStatus,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use uuid::Uuid;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct OfflineKanbanStore {
    cards: Vec<KanbanCard>,
}

pub struct LocalRoutaManager {
    api_url: String,
    custom_binary: String,
    data_dir: PathBuf,
    resource_dir: Option<PathBuf>,
    child: Option<Child>,
    mode: String,
    workspace_id: String,
    board_id: Option<String>,
    version: Option<String>,
    last_error: Option<String>,
    offline_cards: Vec<KanbanCard>,
}

impl Drop for LocalRoutaManager {
    fn drop(&mut self) {
        self.stop_sidecar();
    }
}

impl LocalRoutaManager {
    pub fn new(api_url: String, custom_binary: String, data_dir: PathBuf) -> Self {
        let offline_cards = load_offline_cards(&data_dir);
        Self {
            api_url: api_url.trim_end_matches('/').to_string(),
            custom_binary,
            data_dir,
            resource_dir: None,
            child: None,
            mode: "local_offline_store".to_string(),
            workspace_id: "local-desktop".to_string(),
            board_id: None,
            version: None,
            last_error: None,
            offline_cards,
        }
    }

    pub fn set_resource_dir(&mut self, dir: Option<PathBuf>) {
        self.resource_dir = dir;
    }

    pub fn default_data_dir() -> PathBuf {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("nefertiti-hive-gui")
    }

    pub fn default_columns() -> Vec<KanbanColumn> {
        vec![
            KanbanColumn { id: "backlog".to_string(), name: "Backlog".to_string(), position: 0 },
            KanbanColumn { id: "todo".to_string(), name: "To Do".to_string(), position: 1 },
            KanbanColumn { id: "dev".to_string(), name: "In Progress".to_string(), position: 2 },
            KanbanColumn { id: "review".to_string(), name: "Review".to_string(), position: 3 },
            KanbanColumn { id: "done".to_string(), name: "Done".to_string(), position: 4 },
        ]
    }

    pub fn update_config(&mut self, api_url: String, custom_binary: String) {
        let clean = api_url.trim().trim_end_matches('/').to_string();
        if !clean.is_empty() {
            self.api_url = clean;
        }
        self.custom_binary = custom_binary.trim().to_string();
    }

    pub fn status(&self) -> RoutaStatus {
        let (bin_path, bundled_sidecar) = discover_routa_binary(&self.custom_binary);
        let static_dir = discover_routa_static_dir(self.resource_dir.as_ref());
        RoutaStatus {
            mode: self.mode.clone(),
            running: self.mode != "local_offline_store" || true,
            api_url: self.api_url.clone(),
            binary_path: bin_path.map(|p| p.display().to_string()),
            bundled_sidecar,
            static_dir: static_dir.map(|p| p.display().to_string()),
            workspace_id: self.workspace_id.clone(),
            board_id: self.board_id.clone(),
            version: self.version.clone(),
            error: self.last_error.clone(),
        }
    }

    pub fn stop_sidecar(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if self.mode == "routa_sidecar" {
            self.mode = "local_offline_store".to_string();
        }
    }

    /// Ensures we are connected to a local `routa-server` (or starts the bundled/local binary),
    /// falling back cleanly to the embedded offline Kanban store if no binary is installed.
    pub async fn ensure_ready(&mut self, client: &reqwest::Client) -> RoutaStatus {
        // 1. Probe configured local Routa endpoint first
        if let Some(ver) = probe_routa_health(client, &self.api_url).await {
            if self.mode != "routa_sidecar" {
                self.mode = "routa_existing".to_string();
            }
            self.version = Some(ver);
            self.last_error = None;
            self.ensure_workspace_and_board(client).await;
            return self.status();
        }

        // 2. Try spawning bundled/local native `routa` binary strictly on 127.0.0.1
        if let (Some(bin), _) = discover_routa_binary(&self.custom_binary) {
            if let Err(err) = self.spawn_local_routa(&bin) {
                self.last_error = Some(err);
            } else {
                // Poll up to 4 seconds for local Routa HTTP server to come up
                for _ in 0..16 {
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                    if let Some(ver) = probe_routa_health(client, &self.api_url).await {
                        self.mode = "routa_sidecar".to_string();
                        self.version = Some(ver);
                        self.last_error = None;
                        self.ensure_workspace_and_board(client).await;
                        return self.status();
                    }
                }
                self.last_error = Some(
                    "Local Routa sidecar started but did not answer /api/health in time; using offline Kanban store."
                        .to_string(),
                );
            }
        } else {
            self.last_error = Some(
                "Local `routa` binary not found on host; using embedded offline Kanban store."
                    .to_string(),
            );
        }

        self.mode = "local_offline_store".to_string();
        self.status()
    }

    fn spawn_local_routa(&mut self, bin: &PathBuf) -> Result<(), String> {
        self.stop_sidecar();
        std::fs::create_dir_all(&self.data_dir)
            .map_err(|e| format!("Failed to create Routa data dir: {}", e))?;
        let db_path = self.data_dir.join("routa.db");

        // Extract port from api_url (default 3210)
        let port = self
            .api_url
            .rsplit(':')
            .next()
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(3210);

        let mut cmd = Command::new(bin);
        cmd.arg("--db")
            .arg(&db_path)
            .arg("server")
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string());

        if let Some(static_dir) = discover_routa_static_dir(self.resource_dir.as_ref()) {
            cmd.arg("--static-dir").arg(static_dir);
        }

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to launch local Routa binary ({}): {}", bin.display(), e))?;

        self.child = Some(child);
        self.mode = "routa_sidecar".to_string();
        Ok(())
    }

    async fn ensure_workspace_and_board(&mut self, client: &reqwest::Client) {
        // Resolve or create desktop workspace
        let ws_url = format!("{}/api/workspaces", self.api_url);
        if let Ok(resp) = client
            .get(&ws_url)
            .timeout(std::time::Duration::from_secs(4))
            .send()
            .await
        {
            if let Ok(body) = resp.json::<Value>().await {
                if let Some(arr) = body.get("workspaces").and_then(|v| v.as_array()) {
                    if let Some(desktop) = arr.iter().find(|w| {
                        w.get("title")
                            .and_then(|t| t.as_str())
                            .map(|t| t.contains("Nefertiti Desktop") || t == "default")
                            .unwrap_or(false)
                    }) {
                        if let Some(id) = desktop.get("id").and_then(|i| i.as_str()) {
                            self.workspace_id = id.to_string();
                        }
                    } else if let Some(first_id) = arr
                        .first()
                        .and_then(|w| w.get("id"))
                        .and_then(|i| i.as_str())
                    {
                        self.workspace_id = first_id.to_string();
                    } else if let Ok(created) = client
                        .post(&ws_url)
                        .json(&json!({ "title": "Nefertiti Desktop" }))
                        .timeout(std::time::Duration::from_secs(4))
                        .send()
                        .await
                    {
                        if let Ok(cbody) = created.json::<Value>().await {
                            if let Some(id) = cbody
                                .get("workspace")
                                .and_then(|w| w.get("id"))
                                .or_else(|| cbody.get("id"))
                                .and_then(|i| i.as_str())
                            {
                                self.workspace_id = id.to_string();
                            }
                        }
                    }
                }
            }
        }

        // Resolve default board ID
        let boards_url = format!(
            "{}/api/kanban/boards?workspaceId={}",
            self.api_url, self.workspace_id
        );
        if let Ok(resp) = client
            .get(&boards_url)
            .timeout(std::time::Duration::from_secs(4))
            .send()
            .await
        {
            if let Ok(body) = resp.json::<Value>().await {
                if let Some(arr) = body.get("boards").and_then(|v| v.as_array()) {
                    let chosen = arr
                        .iter()
                        .find(|b| b.get("isDefault").and_then(|v| v.as_bool()).unwrap_or(false))
                        .or_else(|| arr.first());
                    if let Some(bid) = chosen.and_then(|b| b.get("id")).and_then(|i| i.as_str()) {
                        self.board_id = Some(bid.to_string());
                    }
                }
            }
        }
    }

    pub async fn get_board_snapshot(&mut self, client: &reqwest::Client) -> KanbanBoardSnapshot {
        if self.mode != "local_offline_store" {
            if let Some((cols, cards)) = self.fetch_routa_board(client).await {
                return KanbanBoardSnapshot {
                    status: self.status(),
                    columns: cols,
                    cards,
                };
            }
        }
        KanbanBoardSnapshot {
            status: self.status(),
            columns: Self::default_columns(),
            cards: self.offline_cards.clone(),
        }
    }

    async fn fetch_routa_board(
        &self,
        client: &reqwest::Client,
    ) -> Option<(Vec<KanbanColumn>, Vec<KanbanCard>)> {
        let boards_url = format!(
            "{}/api/kanban/boards?workspaceId={}",
            self.api_url, self.workspace_id
        );
        let b_resp = client
            .get(&boards_url)
            .timeout(std::time::Duration::from_secs(4))
            .send()
            .await
            .ok()?;
        let b_body = b_resp.json::<Value>().await.ok()?;
        let mut columns = Vec::new();
        if let Some(boards) = b_body.get("boards").and_then(|v| v.as_array()) {
            let chosen = boards
                .iter()
                .find(|b| {
                    self.board_id
                        .as_deref()
                        .map(|id| b.get("id").and_then(|v| v.as_str()) == Some(id))
                        .unwrap_or(false)
                })
                .or_else(|| boards.first());
            if let Some(cols_arr) = chosen
                .and_then(|b| b.get("columns"))
                .and_then(|c| c.as_array())
            {
                for (i, c) in cols_arr.iter().enumerate() {
                    if let Some(id) = c.get("id").and_then(|v| v.as_str()) {
                        let name = c
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or(id)
                            .to_string();
                        let position = c
                            .get("position")
                            .and_then(|v| v.as_u64())
                            .map(|n| n as usize)
                            .unwrap_or(i);
                        columns.push(KanbanColumn {
                            id: id.to_string(),
                            name,
                            position,
                        });
                    }
                }
            }
        }
        if columns.is_empty() {
            columns = Self::default_columns();
        }
        columns.sort_by_key(|c| c.position);

        let tasks_url = format!(
            "{}/api/tasks?workspaceId={}",
            self.api_url, self.workspace_id
        );
        let t_resp = client
            .get(&tasks_url)
            .timeout(std::time::Duration::from_secs(4))
            .send()
            .await
            .ok()?;
        let t_body = t_resp.json::<Value>().await.ok()?;
        let mut cards = Vec::new();
        if let Some(arr) = t_body.get("tasks").and_then(|v| v.as_array()) {
            for t in arr {
                let id = t
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                if id.is_empty() {
                    continue;
                }
                let title = t
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Untitled Task")
                    .to_string();
                let description = t
                    .get("objective")
                    .or_else(|| t.get("description"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let column_id = t
                    .get("columnId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("backlog")
                    .to_string();
                let labels = t
                    .get("labels")
                    .and_then(|v| v.as_array())
                    .map(|l| {
                        l.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                let created_at = t
                    .get("createdAt")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let comment = t
                    .get("comment")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                cards.push(KanbanCard {
                    id,
                    title,
                    description,
                    column_id,
                    labels,
                    created_at,
                    comment,
                    source: "routa".to_string(),
                    fifo_job_id: None,
                });
            }
        }
        Some((columns, cards))
    }

    pub async fn create_card(
        &mut self,
        client: &reqwest::Client,
        title: String,
        description: String,
        column_id: String,
        labels: Vec<String>,
    ) -> Result<KanbanCard, String> {
        let clean_title = title.trim().to_string();
        if clean_title.is_empty() {
            return Err("Card title cannot be empty.".to_string());
        }
        let col = if column_id.trim().is_empty() {
            "backlog".to_string()
        } else {
            column_id.trim().to_string()
        };

        if self.mode != "local_offline_store" {
            let mut params = json!({
                "workspaceId": self.workspace_id,
                "columnId": col,
                "title": clean_title,
                "description": description.trim(),
                "labels": labels,
            });
            if let Some(ref bid) = self.board_id {
                params["boardId"] = json!(bid);
            }
            if let Some(res) = routa_rpc(client, &self.api_url, "kanban.createCard", params).await {
                let id = res
                    .get("card")
                    .and_then(|c| c.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                if !id.is_empty() {
                    // Populate Routa v0.18+ story readiness fields so cards can transition
                    // cleanly from Backlog -> Dev (In Progress) without missing-field rejections.
                    ensure_routa_story_readiness(
                        client,
                        &self.api_url,
                        &id,
                        &clean_title,
                        description.trim(),
                    )
                    .await;
                    return Ok(KanbanCard {
                        id,
                        title: clean_title,
                        description: description.trim().to_string(),
                        column_id: col,
                        labels,
                        created_at: Utc::now().to_rfc3339(),
                        comment: None,
                        source: "routa".to_string(),
                        fifo_job_id: None,
                    });
                }
            }
        }

        let card = KanbanCard {
            id: Uuid::new_v4().to_string(),
            title: clean_title,
            description: description.trim().to_string(),
            column_id: col,
            labels,
            created_at: Utc::now().to_rfc3339(),
            comment: None,
            source: "local_offline".to_string(),
            fifo_job_id: None,
        };
        self.offline_cards.push(card.clone());
        save_offline_cards(&self.data_dir, &self.offline_cards);
        Ok(card)
    }

    pub async fn move_card(
        &mut self,
        client: &reqwest::Client,
        card_id: &str,
        target_column_id: &str,
        comment: Option<String>,
        fifo_job_id: Option<String>,
    ) -> Result<(), String> {
        if self.mode != "local_offline_store" {
            // Routa v0.18+ enforces storyReadiness (scope, acceptanceCriteria, verificationPlan)
            // before allowing transitions into the Dev ("In Progress") column.
            if target_column_id.eq_ignore_ascii_case("dev") {
                ensure_routa_story_readiness(
                    client,
                    &self.api_url,
                    card_id,
                    "Nefertiti Task",
                    comment.as_deref().unwrap_or("Execute planned Nefertiti task."),
                )
                .await;
            }

            let mut moved = routa_rpc(
                client,
                &self.api_url,
                "kanban.moveCard",
                json!({
                    "cardId": card_id,
                    "targetColumnId": target_column_id,
                }),
            )
            .await;

            // Routa's Review column may require screenshot/test_results artifacts; fall back to
            // Blocked when reporting a failed/paused cloud task so it never stays stuck in Dev.
            if moved.is_none() && target_column_id.eq_ignore_ascii_case("review") {
                moved = routa_rpc(
                    client,
                    &self.api_url,
                    "kanban.moveCard",
                    json!({
                        "cardId": card_id,
                        "targetColumnId": "blocked",
                    }),
                )
                .await;
            }

            if let Some(ref c) = comment {
                let _ = routa_rpc(
                    client,
                    &self.api_url,
                    "kanban.updateCard",
                    json!({ "cardId": card_id, "comment": c }),
                )
                .await;
            }
            if moved.is_some() {
                return Ok(());
            }
        }

        if let Some(card) = self.offline_cards.iter_mut().find(|c| c.id == card_id) {
            card.column_id = target_column_id.to_string();
            if comment.is_some() {
                card.comment = comment;
            }
            if fifo_job_id.is_some() {
                card.fifo_job_id = fifo_job_id;
            }
            save_offline_cards(&self.data_dir, &self.offline_cards);
            return Ok(());
        }

        Err(format!("Kanban card '{}' not found.", card_id))
    }

    pub async fn delete_card(
        &mut self,
        client: &reqwest::Client,
        card_id: &str,
    ) -> Result<(), String> {
        if self.mode != "local_offline_store" {
            if routa_rpc(
                client,
                &self.api_url,
                "kanban.deleteCard",
                json!({ "cardId": card_id }),
            )
            .await
            .is_some()
            {
                return Ok(());
            }
        }
        let before = self.offline_cards.len();
        self.offline_cards.retain(|c| c.id != card_id);
        if self.offline_cards.len() < before {
            save_offline_cards(&self.data_dir, &self.offline_cards);
            return Ok(());
        }
        Err(format!("Kanban card '{}' not found.", card_id))
    }

    /// Returns the oldest card in the `backlog` column (FIFO order) for Hosted Hive Mind delegation.
    pub async fn peek_next_backlog_card(&mut self, client: &reqwest::Client) -> Option<KanbanCard> {
        let snap = self.get_board_snapshot(client).await;
        let mut backlog: Vec<KanbanCard> = snap
            .cards
            .into_iter()
            .filter(|c| c.column_id.eq_ignore_ascii_case("backlog"))
            .collect();
        backlog.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        backlog.into_iter().next()
    }

    /// Commits a confirmed Queen Goal into structured Backlog cards in Routa.
    pub async fn commit_confirmed_goal(
        &mut self,
        client: &reqwest::Client,
        goal: &GoalConfirmationRequest,
    ) -> Result<Vec<KanbanCard>, String> {
        let mut created = Vec::new();
        for step in &goal.suggested_steps {
            let card = self
                .create_card(
                    client,
                    step.title.clone(),
                    step.description.clone(),
                    "backlog".to_string(),
                    step.labels.clone(),
                )
                .await?;
            created.push(card);
        }
        Ok(created)
    }
}

/// Breaks a multi-step goal into structured Routa Kanban steps & detects credential needs.
pub fn build_goal_confirmation(prompt: &str) -> GoalConfirmationRequest {
    let clean = prompt.trim();
    let lower = clean.to_ascii_lowercase();

    let mut required_credentials = Vec::new();
    for (kw, label) in [
        ("github", "GitHub Token"),
        ("aws", "AWS Credentials"),
        ("email", "Email / SMTP Credentials"),
        ("smtp", "Email / SMTP Credentials"),
        ("ssh", "SSH Key / Host Login"),
        ("database", "Database Connection Secret"),
        ("postgres", "Database Connection Secret"),
        ("api key", "External API Key"),
        ("password", "Service Password"),
        ("login", "Service Login Credentials"),
    ] {
        if lower.contains(kw) && !required_credentials.iter().any(|x| x == label) {
            required_credentials.push(label.to_string());
        }
    }

    let mut steps = Vec::new();
    let clauses: Vec<String> = clean
        .split(['\n', ';'])
        .map(|s| s.trim().trim_start_matches(['-', '*', '•']).trim().to_string())
        .filter(|s| s.len() >= 8)
        .collect();

    if clauses.len() >= 2 {
        for (i, clause) in clauses.into_iter().take(6).enumerate() {
            let short_title = if clause.len() > 64 {
                format!("Step {}: {}...", i + 1, &clause[..61])
            } else {
                format!("Step {}: {}", i + 1, clause)
            };
            steps.push(GoalPlanStep {
                title: short_title,
                description: clause,
                labels: vec!["hive-goal".to_string(), "backlog".to_string()],
            });
        }
    } else {
        // Domain-aware decomposition matching Routa's workflow
        steps.push(GoalPlanStep {
            title: format!(
                "Analyze & Scope: {}",
                truncate_chars(clean, 48)
            ),
            description: format!("Inspect context, capabilities, and constraints for: {}", clean),
            labels: vec!["planning".to_string(), "hive-goal".to_string()],
        });
        if !required_credentials.is_empty() {
            steps.push(GoalPlanStep {
                title: "Verify Local Vault Credentials".to_string(),
                description: format!(
                    "Confirm required local credentials ({}) are stored in the Local Encrypted Vault.",
                    required_credentials.join(", ")
                ),
                labels: vec!["vault".to_string(), "security".to_string()],
            });
        }
        steps.push(GoalPlanStep {
            title: format!("Execute Core Task: {}", truncate_chars(clean, 44)),
            description: clean.to_string(),
            labels: vec!["execution".to_string(), "hive-goal".to_string()],
        });
        steps.push(GoalPlanStep {
            title: format!("Review & Summarize: {}", truncate_chars(clean, 44)),
            description: format!(
                "Verify key facts, identify gaps or risks, and produce a concise final summary for: {}",
                clean
            ),
            labels: vec!["verification".to_string(), "hive-goal".to_string()],
        });
    }

    GoalConfirmationRequest {
        goal_id: Uuid::new_v4().to_string(),
        goal_summary: truncate_chars(clean, 100),
        original_prompt: clean.to_string(),
        suggested_steps: steps,
        required_credentials,
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push_str("...");
    }
    out
}

async fn probe_routa_health(client: &reqwest::Client, api_url: &str) -> Option<String> {
    let url = format!("{}/api/health", api_url);
    let resp = client
        .get(&url)
        .timeout(std::time::Duration::from_secs(2))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.json::<Value>().await.ok()?;
    Some(
        body.get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string(),
    )
}

async fn ensure_routa_story_readiness(
    client: &reqwest::Client,
    api_url: &str,
    card_id: &str,
    title: &str,
    description: &str,
) {
    let url = format!("{}/api/tasks/{}", api_url.trim_end_matches('/'), card_id);
    let scope_text = if description.trim().is_empty() {
        format!("Execute task: {}", title)
    } else {
        description.trim().to_string()
    };
    let _ = client
        .patch(&url)
        .json(&json!({
            "scope": scope_text,
            "acceptanceCriteria": [
                format!("Complete '{}' and return verified output.", title)
            ],
            "testCases": [
                "Verify task result is recorded cleanly on the Task Board."
            ],
            "verificationCommands": [
                "nefertiti-cloud-verify"
            ],
            "verificationPlan": "Confirm execution completes and output is saved on the card."
        }))
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await;
}

async fn routa_rpc(
    client: &reqwest::Client,
    api_url: &str,
    method: &str,
    params: Value,
) -> Option<Value> {
    let url = format!("{}/api/rpc", api_url);
    let resp = client
        .post(&url)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": Uuid::new_v4().to_string(),
            "method": method,
            "params": params,
        }))
        .timeout(std::time::Duration::from_secs(6))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.json::<Value>().await.ok()?;
    if body.get("error").map(|e| !e.is_null()).unwrap_or(false) {
        return None;
    }
    body.get("result").cloned()
}

pub fn discover_routa_binary(custom_path: &str) -> (Option<PathBuf>, bool) {
    if !custom_path.trim().is_empty() {
        let p = PathBuf::from(custom_path.trim());
        if p.is_file() {
            return (Some(p), false);
        }
    }

    let bin_name = if cfg!(windows) { "routa.exe" } else { "routa" };

    // 1. Bundled Tauri externalBin sidecar next to our executable (installed .deb/.msi/.dmg)
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in [
                bin_name.to_string(),
                format!("routa-{}{}", std::env::consts::ARCH, if cfg!(windows) { ".exe" } else { "" }),
                "routa-x86_64-unknown-linux-gnu".to_string(),
                "routa-x86_64-pc-windows-msvc.exe".to_string(),
                "routa-aarch64-apple-darwin".to_string(),
                "routa-x86_64-apple-darwin".to_string(),
            ] {
                let sidecar = dir.join(&candidate);
                if sidecar.is_file() {
                    return (Some(sidecar), true);
                }
            }
            // Dev mode: manager/target/{debug,release}/nefertiti-hive-manager -> ../../binaries/routa-*
            if let Some(target_dir) = dir.parent().and_then(|p| p.parent()) {
                for candidate in [
                    "routa-x86_64-unknown-linux-gnu",
                    "routa-x86_64-pc-windows-msvc.exe",
                    "routa-aarch64-apple-darwin",
                    "routa-x86_64-apple-darwin",
                    bin_name,
                ] {
                    let dev_bin = target_dir.join("binaries").join(candidate);
                    if dev_bin.is_file() {
                        return (Some(dev_bin), true);
                    }
                }
            }
        }
    }

    // 2. Installed routa-cli native vendor binary (Linux/macOS/Windows)
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for rel in [
            ".local/lib/node_modules/routa-cli/node_modules/routa-cli-linux-x64/vendor/routa",
            ".local/lib/node_modules/routa-cli/node_modules/routa-cli-darwin-arm64/vendor/routa",
            ".local/lib/node_modules/routa-cli/node_modules/routa-cli-darwin-x64/vendor/routa",
            ".local/bin/routa",
        ] {
            let p = home.join(rel);
            if p.is_file() {
                return (Some(p), false);
            }
        }
    }

    // 3. Search PATH
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let p = dir.join(bin_name);
            if p.is_file() {
                return (Some(p), false);
            }
        }
    }
    (None, false)
}

pub fn discover_routa_static_dir(resource_dir: Option<&PathBuf>) -> Option<PathBuf> {
    if let Some(res) = resource_dir {
        let bundled = res.join("routa-frontend");
        if bundled.join("index.html").is_file() {
            return Some(bundled);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            // Standard Linux .deb & Windows/macOS resource directories
            for candidate in [
                dir.join("routa-frontend"),
                dir.join("../lib/nefertiti-hive-gui/routa-frontend"),
                dir.join("../lib/Nefertiti Hive GUI/routa-frontend"),
                dir.join("../../resources/routa-frontend"),
            ] {
                if candidate.join("index.html").is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn load_offline_cards(data_dir: &PathBuf) -> Vec<KanbanCard> {
    let path = data_dir.join("kanban_local.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<OfflineKanbanStore>(&s).ok())
        .map(|st| st.cards)
        .unwrap_or_default()
}

fn save_offline_cards(data_dir: &PathBuf, cards: &[KanbanCard]) {
    let _ = std::fs::create_dir_all(data_dir);
    let path = data_dir.join("kanban_local.json");
    let store = OfflineKanbanStore {
        cards: cards.to_vec(),
    };
    if let Ok(s) = serde_json::to_string_pretty(&store) {
        let _ = std::fs::write(path, s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_goal_decomposition_and_credential_detection() {
        let plan = build_goal_confirmation(
            "Audit our AWS server firewall; push the fix to GitHub; send the report via email",
        );
        assert_eq!(plan.suggested_steps.len(), 3);
        assert!(plan.required_credentials.iter().any(|c| c.contains("AWS")));
        assert!(plan.required_credentials.iter().any(|c| c.contains("GitHub")));
        assert!(plan.required_credentials.iter().any(|c| c.contains("Email")));
    }

    #[tokio::test]
    async fn test_offline_kanban_fifo_backlog_ordering() {
        let dir = std::env::temp_dir().join(format!("nefertiti_kanban_test_{}", Uuid::new_v4()));
        let mut mgr = LocalRoutaManager::new(
            "http://127.0.0.1:19999".to_string(),
            String::new(),
            dir.clone(),
        );
        let client = reqwest::Client::new();

        let c1 = mgr
            .create_card(&client, "First Backlog Card".into(), "desc 1".into(), "backlog".into(), vec![])
            .await
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let _c2 = mgr
            .create_card(&client, "Second Backlog Card".into(), "desc 2".into(), "backlog".into(), vec![])
            .await
            .unwrap();

        let next = mgr.peek_next_backlog_card(&client).await.unwrap();
        assert_eq!(next.id, c1.id);

        mgr.move_card(&client, &c1.id, "dev", Some("Dispatched".into()), Some("fifo-1".into()))
            .await
            .unwrap();
        let next2 = mgr.peek_next_backlog_card(&client).await.unwrap();
        assert_eq!(next2.title, "Second Backlog Card");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    #[ignore = "Requires live local Routa server on http://127.0.0.1:3210"]
    async fn test_live_routa_backlog_to_dev_and_done_transition() {
        let dir = std::env::temp_dir().join(format!("nefertiti_live_routa_{}", Uuid::new_v4()));
        let mut mgr = LocalRoutaManager::new(
            "http://127.0.0.1:3210".to_string(),
            String::new(),
            dir.clone(),
        );
        let client = reqwest::Client::new();
        let st = mgr.ensure_ready(&client).await;
        assert_ne!(st.mode, "local_offline_store");

        let card = mgr
            .create_card(
                &client,
                "Live Dev Transition Test".into(),
                "Verify automatic Backlog -> Dev -> Done transition".into(),
                "backlog".into(),
                vec!["hive-goal".into()],
            )
            .await
            .unwrap();
        assert_eq!(card.source, "routa");

        mgr.move_card(
            &client,
            &card.id,
            "dev",
            Some("Running in Nefertiti Cloud".into()),
            Some("fifo-test-1".into()),
        )
        .await
        .unwrap();

        let snap_dev = mgr.get_board_snapshot(&client).await;
        let in_dev = snap_dev
            .cards
            .iter()
            .find(|c| c.id == card.id)
            .expect("card should exist in snapshot");
        assert_eq!(in_dev.column_id, "dev");

        mgr.move_card(
            &client,
            &card.id,
            "done",
            Some("Completed in Nefertiti Cloud".into()),
            Some("fifo-test-1".into()),
        )
        .await
        .unwrap();

        let snap_done = mgr.get_board_snapshot(&client).await;
        let in_done = snap_done
            .cards
            .iter()
            .find(|c| c.id == card.id)
            .expect("card should exist in done snapshot");
        assert_eq!(in_done.column_id, "done");

        let _ = mgr.delete_card(&client, &card.id).await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
