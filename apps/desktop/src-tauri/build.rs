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
            "read_inbox",
            "open_update_page",
            "send",
            "reply",
            "steer",
            "grant_worker",
            "revoke_worker",
        ]),
    ))
    .expect("build Relay desktop");
}
