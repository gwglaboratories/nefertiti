pub mod chat_router;
pub mod commands;
pub mod engines_manager;
pub mod hive_bridge;
pub mod local_vault;
pub mod models;
pub mod net_monitor;
pub mod packet_monitor;
pub mod posture_scan;
pub mod pq_bridge;
pub mod resource_monitor;
pub mod routa_manager;

use commands::{
    activate_free_7_day_trial, audio_stt_transcribe, audio_tts_synthesize, audio_voice_status,
    chat_clear_history, chat_dismiss_confirmation, chat_get_history, chat_send_message,
    clear_packet_buffer, connect_hive, delegate_remediation_to_hive, disconnect_hive,
    dismiss_trial_offer, engines_start_or_connect, engines_status, engines_stop,
    establish_pq_tunnel, export_audit_json, export_packets_csv, export_packets_json,
    fetch_hive_overview, get_hive_status, get_hosted_mcp_capabilities, get_network_snapshot,
    get_packet_status, get_packets, get_passive_security_findings, get_settings,
    get_system_resources, kanban_commit_goal, kanban_create_card,
    kanban_delegate_next_backlog_fifo, kanban_delete_card, kanban_get_board, kanban_move_card,
    kanban_poll_cloud_jobs, laya_model_cancel_download, laya_model_import_archive,
    laya_model_start_download, laya_model_status, laya_submit_feedback, list_local_llm_models,
    open_external_url,
    poll_active_cloud_jobs_inner, routa_start_or_connect, routa_status, routa_stop,
    run_posture_scan, set_packet_capture_paused, sync_hosted_mcp, update_settings,
    vault_clear_subscription_key, vault_delete, vault_get_subscription_key_status, vault_list,
    vault_lock, vault_reveal, vault_set_subscription_key, vault_status, vault_unlock,
    vault_upsert, ManagerState, SharedManagerState,
};
use net_monitor::capture_network_snapshot;
use std::sync::Arc;
use tauri::{Emitter, Manager};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let shared_state: SharedManagerState = Arc::new(ManagerState::new());
    let bg_state = Arc::clone(&shared_state);
    let routa_boot_state = Arc::clone(&shared_state);
    let engines_boot_state = Arc::clone(&shared_state);
    let res_state = Arc::clone(&shared_state);
    let cloud_poll_state = Arc::clone(&shared_state);
    let exit_state = Arc::clone(&shared_state);

    tauri::Builder::default()
        .manage(shared_state)
        .setup(move |app| {
            // 1. Start native auditable packet capture (AF_PACKET raw socket on Linux, graceful fallback)
            bg_state.packet_engine.start_background_capture();

            // 2. Connect or spawn bundled local Routa Kanban sidecar strictly on 127.0.0.1
            let resource_dir = app.path().resource_dir().ok();
            let engines_res_dir = resource_dir.clone();
            tauri::async_runtime::spawn(async move {
                let mut routa = routa_boot_state.routa.write().await;
                routa.set_resource_dir(resource_dir);
                let _ = routa.ensure_ready(&routa_boot_state.http_client).await;
            });

            // 2b. Connect or spawn bundled Guardrails & Laya sidecars strictly on 127.0.0.1 (100% offline)
            tauri::async_runtime::spawn(async move {
                let mut engines = engines_boot_state.engines.write().await;
                engines.set_resource_dir(engines_res_dir);
                let _ = engines.ensure_ready(&engines_boot_state.http_client).await;
            });

            // 3. Periodic 2s OS socket snapshot & process index refresh
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(2));
                loop {
                    interval.tick().await;
                    let trusted = bg_state.settings.read().await.trusted_hosts.clone();
                    if let Ok(snap) =
                        tokio::task::spawn_blocking(move || capture_network_snapshot(&trusted)).await
                    {
                        bg_state.packet_engine.update_process_index(&snap);
                        *bg_state.last_network.write().await = Some(snap.clone());
                        let _ = handle.emit("network:snapshot", &snap);
                    }
                }
            });

            // 4. Periodic 3s CPU / RAM utilization sampler (triggers 95% Free 7-Day Trial popup)
            let res_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(3));
                loop {
                    interval.tick().await;
                    let paid = res_state.hive.read().await.paid_plan_enabled;
                    let metrics = {
                        let mut mon = res_state.resource_monitor.write().await;
                        mon.sample(paid)
                    };
                    let _ = res_handle.emit("system:resource_metrics", &metrics);
                    if metrics.trial_popup_eligible {
                        let _ = res_handle.emit("system:trial_offer_triggered", &metrics);
                    }
                }
            });

            // 5. Periodic 4s Cloud Task poller (auto-fetches finished cloud results & moves cards to Done)
            let cloud_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(4));
                loop {
                    interval.tick().await;
                    let updates = poll_active_cloud_jobs_inner(&cloud_poll_state).await;
                    for upd in updates {
                        let _ = cloud_handle.emit("kanban:cloud_job_updated", &upd);
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // Security & Packet Monitor
            get_network_snapshot,
            run_posture_scan,
            get_passive_security_findings,
            get_packet_status,
            get_packets,
            set_packet_capture_paused,
            clear_packet_buffer,
            export_packets_json,
            export_packets_csv,
            export_audit_json,
            // System CPU / RAM Load & 95% Trial Offer
            get_system_resources,
            dismiss_trial_offer,
            // Local Encrypted Credential Vault & Pre-Built Subscription Key Container
            vault_status,
            vault_unlock,
            vault_lock,
            vault_list,
            vault_upsert,
            vault_reveal,
            vault_delete,
            vault_get_subscription_key_status,
            vault_set_subscription_key,
            vault_clear_subscription_key,
            // Local Routa & Kanban Board
            routa_status,
            routa_start_or_connect,
            routa_stop,
            // Bundled NeMo Guardrails & Laya Sidecars + Opt-In Laya Model Downloader
            engines_status,
            engines_start_or_connect,
            engines_stop,
            laya_model_status,
            laya_model_start_download,
            laya_model_cancel_download,
            laya_model_import_archive,
            kanban_get_board,
            kanban_create_card,
            kanban_move_card,
            kanban_delete_card,
            kanban_commit_goal,
            kanban_delegate_next_backlog_fifo,
            kanban_poll_cloud_jobs,
            // Chat, Laya Feedback & Voice (TTS/STT) Pipeline
            chat_get_history,
            chat_send_message,
            chat_clear_history,
            chat_dismiss_confirmation,
            laya_submit_feedback,
            audio_voice_status,
            audio_tts_synthesize,
            audio_stt_transcribe,
            // Settings & Paid Plan Post-Quantum Bridge (ML-KEM-768 + No-Logs LLM + MCP + FIFO)
            get_settings,
            update_settings,
            list_local_llm_models,
            get_hive_status,
            establish_pq_tunnel,
            activate_free_7_day_trial,
            connect_hive,
            disconnect_hive,
            sync_hosted_mcp,
            get_hosted_mcp_capabilities,
            fetch_hive_overview,
            delegate_remediation_to_hive,
            // Native OS browser URL launcher
            open_external_url,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Nefertiti Hive GUI")
        .run(move |_app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                if let Ok(mut routa) = exit_state.routa.try_write() {
                    routa.stop_sidecar();
                }
                if let Ok(mut engines) = exit_state.engines.try_write() {
                    engines.stop_all();
                }
            }
        });
}
