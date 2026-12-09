pub mod chat_router;
pub mod commands;
pub mod hive_bridge;
pub mod local_vault;
pub mod models;
pub mod net_monitor;
pub mod packet_monitor;
pub mod posture_scan;
pub mod routa_manager;

use commands::{
    chat_clear_history, chat_get_history, chat_send_message, clear_packet_buffer, connect_hive,
    delegate_remediation_to_hive, disconnect_hive, export_audit_json, export_packets_csv,
    export_packets_json, fetch_hive_overview, get_hive_status, get_hosted_mcp_capabilities,
    get_network_snapshot, get_packet_status, get_packets, get_settings, kanban_commit_goal,
    kanban_create_card, kanban_delegate_next_backlog_fifo, kanban_delete_card, kanban_get_board,
    kanban_move_card, routa_start_or_connect, routa_status, routa_stop, run_posture_scan,
    set_packet_capture_paused, sync_hosted_mcp, update_settings, vault_delete, vault_list,
    vault_lock, vault_reveal, vault_status, vault_unlock, vault_upsert, ManagerState,
    SharedManagerState,
};
use net_monitor::capture_network_snapshot;
use std::sync::Arc;
use tauri::{Emitter, Manager};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let shared_state: SharedManagerState = Arc::new(ManagerState::new());
    let bg_state = Arc::clone(&shared_state);
    let routa_boot_state = Arc::clone(&shared_state);

    tauri::Builder::default()
        .manage(shared_state)
        .setup(move |app| {
            // 1. Start native auditable packet capture (AF_PACKET raw socket on Linux, graceful fallback)
            bg_state.packet_engine.start_background_capture();

            // 2. Connect or spawn bundled local Routa Kanban sidecar strictly on 127.0.0.1
            let resource_dir = app.path().resource_dir().ok();
            tauri::async_runtime::spawn(async move {
                let mut routa = routa_boot_state.routa.write().await;
                routa.set_resource_dir(resource_dir);
                let _ = routa.ensure_ready(&routa_boot_state.http_client).await;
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
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // Security & Packet Monitor
            get_network_snapshot,
            run_posture_scan,
            get_packet_status,
            get_packets,
            set_packet_capture_paused,
            clear_packet_buffer,
            export_packets_json,
            export_packets_csv,
            export_audit_json,
            // Local Encrypted Credential Vault
            vault_status,
            vault_unlock,
            vault_lock,
            vault_list,
            vault_upsert,
            vault_reveal,
            vault_delete,
            // Local Routa & Kanban Board
            routa_status,
            routa_start_or_connect,
            routa_stop,
            kanban_get_board,
            kanban_create_card,
            kanban_move_card,
            kanban_delete_card,
            kanban_commit_goal,
            kanban_delegate_next_backlog_fifo,
            // Offline Chat & Goal Confirmation
            chat_get_history,
            chat_send_message,
            chat_clear_history,
            // Settings & Paid Plan Cloud Bridge (No-Logs LLM + MCP + FIFO)
            get_settings,
            update_settings,
            get_hive_status,
            connect_hive,
            disconnect_hive,
            sync_hosted_mcp,
            get_hosted_mcp_capabilities,
            fetch_hive_overview,
            delegate_remediation_to_hive,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Nefertiti Hive GUI");
}
