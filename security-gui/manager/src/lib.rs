pub mod commands;
pub mod hive_bridge;
pub mod models;
pub mod net_monitor;
pub mod posture_scan;

use commands::{
    connect_hive, delegate_remediation_to_hive, disconnect_hive, export_audit_json,
    fetch_hive_overview, get_hive_status, get_network_snapshot, get_settings, run_posture_scan,
    update_settings, ManagerState, SharedManagerState,
};
use net_monitor::capture_network_snapshot;
use std::sync::Arc;
use tauri::Emitter;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let shared_state: SharedManagerState = Arc::new(ManagerState::new());
    let bg_state = Arc::clone(&shared_state);

    tauri::Builder::default()
        .manage(shared_state)
        .setup(move |app| {
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(2));
                loop {
                    interval.tick().await;
                    let trusted = bg_state.settings.read().await.trusted_hosts.clone();
                    if let Ok(snap) =
                        tokio::task::spawn_blocking(move || capture_network_snapshot(&trusted)).await
                    {
                        *bg_state.last_network.write().await = Some(snap.clone());
                        let _ = handle.emit("network:snapshot", &snap);
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_network_snapshot,
            run_posture_scan,
            get_settings,
            update_settings,
            get_hive_status,
            connect_hive,
            disconnect_hive,
            fetch_hive_overview,
            delegate_remediation_to_hive,
            export_audit_json,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Nefertiti Security GUI Layer");
}
