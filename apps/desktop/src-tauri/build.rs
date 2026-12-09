fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "connect",
            "connection_status",
            "disconnect",
            "forget_connection",
            "list_pods",
            "read_pod",
            "read_thread",
            "open_update_page",
            "send",
            "reply",
            "steer",
            "handoff",
            "claim",
            "grant_worker",
            "revoke_worker",
            "list_join_requests",
            "write_join_request",
        ]),
    ))
    .expect("build Relay desktop");
}
