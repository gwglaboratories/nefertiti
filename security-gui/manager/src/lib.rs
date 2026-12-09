pub mod commands;
pub mod hive_bridge;
pub mod models;
pub mod net_monitor;
pub mod packet_monitor;
pub mod posture_scan;

use commands::{
    clear_packet_buffer, connect_hive, delegate_remediation_to_hive, disconnect_hive,
    export_audit_json, export_packets_csv, export_packets_json, fetch_hive_overview,
    get_hive_status, get_network_snapshot, get_packet_status, get_packets, get_settings,
    run_posture_scan, set_packet_capture_paused, update_settings, ManagerState,
    SharedManagerState,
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
            // Start native packet capture (AF_PACKET raw socket on Linux, graceful socket fallback otherwise)
            bg_state.packet_engine.start_background_capture();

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
            get_packet_status,
            get_packets,
            set_packet_capture_paused,
            clear_packet_buffer,
            export_packets_json,
            export_packets_csv,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Nefertiti Security GUI Layer");
}
