fn main() -> tauri::Result<()> {
    relay_desktop::configure(tauri::Builder::default()).run(tauri::generate_context!())
}
