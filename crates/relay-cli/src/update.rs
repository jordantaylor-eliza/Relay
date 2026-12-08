use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    process::{Command, Stdio},
};

const INSTALLER: &str = include_str!("../../../scripts/install-preview.sh");

pub(crate) fn run() -> Result<(), &'static str> {
    if !cfg!(target_os = "macos") {
        return Err("update requires macOS");
    }
    let executable = env::current_exe().map_err(|_| "could not locate executable")?;
    let dir = executable
        .parent()
        .ok_or("not a managed preview installation")?;
    let target = dir.join("relay");
    let marker = dir.join(".relay-preview-sha256");
    if executable != target
        || !fs::symlink_metadata(&target)
            .map_err(|_| "not a managed preview installation")?
            .file_type()
            .is_file()
        || !fs::symlink_metadata(&marker)
            .map_err(|_| "not a managed preview installation")?
            .file_type()
            .is_file()
    {
        return Err("not a managed preview installation");
    }
    let expected = fs::read_to_string(marker).map_err(|_| "not a managed preview installation")?;
    let bytes = fs::read(&target).map_err(|_| "not a managed preview installation")?;
    let actual: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if expected != format!("{actual}\n") {
        return Err("not a managed preview installation");
    }
    let token = match env::var("RELAY_GITHUB_TOKEN") {
        Ok(token) if !token.is_empty() => token,
        _ => {
            let output = Command::new("gh")
                .args(["auth", "token", "--hostname", "github.com"])
                .stderr(Stdio::null())
                .output()
                .map_err(|_| "set RELAY_GITHUB_TOKEN or sign in with gh")?;
            if !output.status.success() {
                return Err("set RELAY_GITHUB_TOKEN or sign in with gh");
            }
            String::from_utf8(output.stdout)
                .map_err(|_| "invalid GitHub token")?
                .trim()
                .to_owned()
        }
    };
    let mut child = Command::new("/bin/bash")
        .arg("-s")
        .env_remove("BASH_ENV")
        .env("RELAY_GITHUB_TOKEN", token)
        .env("RELAY_INSTALL_DIR", dir)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| "could not start installer")?;
    child
        .stdin
        .take()
        .ok_or("could not start installer")?
        .write_all(INSTALLER.as_bytes())
        .map_err(|_| "could not start installer")?;
    if child.wait().map_err(|_| "installer failed")?.success() {
        Ok(())
    } else {
        Err("installer failed")
    }
}
