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
        ]),
    ))
    .expect("build Relay desktop");
}
