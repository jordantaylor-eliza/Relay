use std::{
    fmt::Write as _,
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Write},
    net::{Ipv4Addr, TcpListener},
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use data_encoding::HEXLOWER;
use rcgen::{CertificateParams, KeyPair};
use relay_schema::Identifier;
use rustls::pki_types::{CertificateDer, pem::PemObject};
use security_framework_sys::random::{SecRandomCopyBytes, kSecRandomDefault};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha512};
use time::OffsetDateTime;
use tokio::{
    io::AsyncReadExt,
    process::{Child, Command},
};
use x509_parser::parse_x509_certificate;
use zeroize::Zeroizing;

use crate::{
    pin::Pin,
    transport::{ConnectionError, Endpoint, PodList, PodRole, RelayClient, validate_token},
    views::PodId,
};

const OWNER: &str = "relay-desktop-owner";
const TOKENS: &str = "tokens";
const LEAF: &str = "tls.pem";
const MANIFEST: &str = "workspace.json";
const MAX_TOKENS: usize = 64 * 1024;
const FAILED: ConnectionError = ConnectionError::Workspace;

#[derive(Deserialize, Serialize, PartialEq, Eq)]
pub struct ParentPod {
    name: Identifier,
    purpose: String,
}

impl ParentPod {
    pub fn new(name: String, purpose: String) -> Result<Self, ConnectionError> {
        let name = name
            .try_into()
            .map_err(|_| ConnectionError::InvalidWorkspace)?;
        if purpose.len() > 256 || purpose.trim().is_empty() || purpose.chars().any(char::is_control)
        {
            return Err(ConnectionError::InvalidWorkspace);
        }
        Ok(Self { name, purpose })
    }
}

#[derive(Deserialize, Serialize)]
struct Manifest {
    parent: ParentPod,
    port: u16,
    root_device: u64,
    root_inode: u64,
    ready: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSetup {
    pub endpoint: Endpoint,
    pub spki_sha512: String,
    pub pod: Identifier,
    #[serde(skip)]
    pub expires: i64,
}

struct WorkspaceLock(File);

impl Drop for WorkspaceLock {
    fn drop(&mut self) {
        // A child between fork and exec can still hold a copy of this descriptor.
        let _ = self.0.unlock();
    }
}

/// One app-owned workspace. Holding the private lock prevents two app instances from
/// starting or changing the same workspace concurrently.
pub struct Workspace {
    data: PathBuf,
    binary: PathBuf,
    child: Option<Child>,
    lock: Option<WorkspaceLock>,
}

impl Workspace {
    pub fn new(data: PathBuf, binary: PathBuf) -> Self {
        Self {
            data,
            binary,
            child: None,
            lock: None,
        }
    }

    fn directory(&self) -> PathBuf {
        self.data.join("managed-workspace")
    }

    fn root(&self) -> PathBuf {
        self.directory().join("root")
    }

    fn manifest(&self) -> Result<Option<Manifest>, ConnectionError> {
        match private_metadata(&self.data, true) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result.map_err(|_| FAILED)?,
        };
        let directory = self.directory();
        match private_metadata(&directory, true) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result.map_err(|_| FAILED)?,
        };
        let manifest: Manifest =
            serde_json::from_slice(&read_private(&directory.join(MANIFEST), 4096)?)
                .map_err(|_| FAILED)?;
        let root = private_metadata(&self.root(), true).map_err(|_| FAILED)?;
        if manifest.port == 0
            || root.dev() != manifest.root_device
            || root.ino() != manifest.root_inode
        {
            return Err(FAILED);
        }
        Ok(Some(manifest))
    }

    pub fn saved(&self) -> Result<Option<(Endpoint, bool)>, ConnectionError> {
        self.manifest()?
            .map(|manifest| Ok((endpoint(manifest.port)?, manifest.ready)))
            .transpose()
    }

    pub(crate) fn lock(&mut self) -> Result<(), ConnectionError> {
        if self.lock.is_none() {
            match DirBuilder::new().mode(0o700).create(&self.data) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(_) => return Err(FAILED),
            };
            private_metadata(&self.data, true).map_err(|_| FAILED)?;
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(self.data.join(".workspace-lock"))
                .map_err(|_| FAILED)?;
            check_private(&file, false).map_err(|_| FAILED)?;
            file.try_lock().map_err(|_| FAILED)?;
            self.lock = Some(WorkspaceLock(file));
        }
        Ok(())
    }

    pub async fn create(&mut self, parent: ParentPod) -> Result<Endpoint, ConnectionError> {
        self.lock()?;
        if let Some(saved) = self.manifest()? {
            return if !saved.ready && saved.parent == parent {
                endpoint(saved.port)
            } else {
                Err(ConnectionError::WorkspaceExists)
            };
        }
        let stage = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(&self.data)
            .map_err(|_| FAILED)?;
        let root = stage.path().join("root");
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .and_then(|listener| listener.local_addr())
            .map_err(|_| FAILED)?
            .port();
        if !self.bootstrap(&root, &["init"]).await?.success() {
            return Err(FAILED);
        }
        let metadata = private_metadata(&root, true).map_err(|_| FAILED)?;
        let manifest = Manifest {
            parent,
            port,
            root_device: metadata.dev(),
            root_inode: metadata.ino(),
            ready: false,
        };
        save_manifest(stage.path(), &manifest)?;
        fs::rename(stage.path(), self.directory()).map_err(|_| FAILED)?;
        endpoint(port)
    }

    pub async fn create_and_start(
        &mut self,
        parent: ParentPod,
        owner_token: impl FnOnce(&Endpoint) -> Result<Zeroizing<Vec<u8>>, ConnectionError>,
        delete_owner: impl FnOnce(&Endpoint) -> Result<(), ConnectionError>,
    ) -> Result<(RelayClient, PodList, AgentSetup), ConnectionError> {
        self.lock()?;
        if self.saved()?.is_some() {
            return Err(ConnectionError::WorkspaceExists);
        }
        let endpoint = self.create(parent).await?;
        let result = match owner_token(&endpoint) {
            Ok(token) => self.start(&token, false).await,
            Err(error) => Err(error),
        };
        if result.is_err() {
            delete_owner(&endpoint)?;
            self.remove().await?;
        }
        result
    }

    pub fn needs_owner(&self) -> Result<bool, ConnectionError> {
        let manifest = self.manifest()?.ok_or(FAILED)?;
        match private_metadata(&self.directory().join(TOKENS), false) {
            Ok(_) => Ok(false),
            Err(error) if error.kind() == io::ErrorKind::NotFound && !manifest.ready => Ok(true),
            Err(_) => Err(FAILED),
        }
    }

    pub(crate) fn owner_mappings(&self) -> Result<Option<String>, ConnectionError> {
        if self.needs_owner()? {
            return Ok(None);
        }
        read_mappings(&self.directory().join(TOKENS)).map(Some)
    }

    pub async fn start(
        &mut self,
        token: &[u8],
        rotate: bool,
    ) -> Result<(RelayClient, PodList, AgentSetup), ConnectionError> {
        self.lock()?;
        let mut manifest = self.manifest()?.ok_or(FAILED)?;
        let endpoint = endpoint(manifest.port)?;
        validate_token(token)?;
        let mapping = owner_mapping(token);
        let directory = self.directory();
        let root = self.root();
        self.stop().await;
        let tokens = directory.join(TOKENS);
        if self.needs_owner()? {
            replace_private(&tokens, format!("{mapping}\n").as_bytes())?;
        }
        let mappings = read_mappings(&tokens)?;
        if !mappings.lines().any(|line| line == mapping) {
            return Err(ConnectionError::Authentication);
        }
        if !manifest.ready {
            // A prior attempt may have committed the pod. Verify it through authenticated MCP below.
            let purpose = format!("--purpose={}", manifest.parent.purpose);
            self.bootstrap(
                &root,
                &[
                    "pod",
                    "create",
                    &purpose,
                    "--",
                    manifest.parent.name.as_str(),
                ],
            )
            .await?;
        }
        let path = directory.join(LEAF);
        let mut leaf = match private_metadata(&path, false) {
            Ok(_) if rotate => None,
            Ok(_) => Some(read_leaf(&path)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound && !manifest.ready => None,
            Err(_) => return Err(FAILED),
        };
        let now = OffsetDateTime::now_utc();
        if rotate
            || leaf
                .as_ref()
                .is_none_or(|(_, expires)| *expires <= now.unix_timestamp())
        {
            let mut params = CertificateParams::new(vec![Ipv4Addr::LOCALHOST.to_string()])
                .map_err(|_| FAILED)?;
            params.not_before = now - time::Duration::minutes(1);
            params.not_after = now + time::Duration::days(30);
            let key = KeyPair::generate().map_err(|_| FAILED)?;
            let cert = params.self_signed(&key).map_err(|_| FAILED)?;
            let mut pem = Zeroizing::new(key.serialize_pem());
            pem.push_str(&cert.pem());
            replace_private(&path, pem.as_bytes())?;
            leaf = Some(read_leaf(&path)?);
        }
        let (pin, expires) = leaf.ok_or(FAILED)?;
        let client = RelayClient::with_tls(endpoint.clone(), token, pin.tls()?)?;
        let mut child = self
            .command(&root)
            .args([
                "mcp",
                "--http",
                "--app-managed",
                "--port",
                &manifest.port.to_string(),
                "--token-file",
            ])
            .arg(tokens)
            .arg("--tls-cert")
            .arg(&path)
            .arg("--tls-key")
            .arg(&path)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| FAILED)?;
        let expected = format!("Relay MCP listening at {}\n", endpoint.as_str());
        let mut ready = vec![0; expected.len()];
        let mut stderr = child.stderr.take().ok_or(FAILED)?;
        tokio::time::timeout(Duration::from_secs(5), stderr.read_exact(&mut ready))
            .await
            .map_err(|_| FAILED)?
            .map_err(|_| FAILED)?;
        if ready != expected.as_bytes() {
            return Err(FAILED);
        }
        client.initialize().await?;
        let listing = client.list_pods().await?;
        let pod = PodId::try_from(manifest.parent.name.to_string()).map_err(|_| FAILED)?;
        if listing.actor.as_str() != OWNER
            || !listing.pods.iter().any(|entry| {
                entry.id == pod
                    && matches!(entry.role, PodRole::Owner)
                    && entry.purpose.as_deref() == Some(&manifest.parent.purpose)
            })
        {
            return Err(ConnectionError::Authentication);
        }
        if !manifest.ready {
            manifest.ready = true;
            save_manifest(&directory, &manifest)?;
        }
        self.child = Some(child);
        Ok((
            client,
            listing,
            AgentSetup {
                endpoint,
                spki_sha512: pin.hex(),
                pod: manifest.parent.name,
                expires,
            },
        ))
    }

    pub fn provision(&self, agent: Identifier, token: &[u8]) -> Result<(), ConnectionError> {
        if agent.as_str() == OWNER {
            return Err(ConnectionError::InvalidWorkspace);
        }
        validate_token(token)?;
        let path = self.directory().join(TOKENS);
        let mut mappings = read_mappings(&path)?;
        let digest = HEXLOWER.encode(&Sha512::digest(token));
        for line in mappings.lines() {
            let (existing_digest, existing_agent) = line.split_once(' ').ok_or(FAILED)?;
            if existing_digest == digest && existing_agent == agent.as_str() {
                return Ok(());
            }
            if existing_digest == digest || existing_agent == agent.as_str() {
                return Err(ConnectionError::AgentCredentialConflict);
            }
        }
        writeln!(mappings, "{digest} {agent}").map_err(|_| FAILED)?;
        if mappings.len() > MAX_TOKENS {
            return Err(ConnectionError::RequestTooLarge);
        }
        replace_private(&path, mappings.as_bytes())
    }

    pub async fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill().await;
        }
    }

    pub async fn remove(&mut self) -> Result<(), ConnectionError> {
        self.lock()?;
        self.stop().await;
        if self.manifest()?.is_some() {
            fs::remove_dir_all(self.directory()).map_err(|_| FAILED)?;
        }
        self.lock = None;
        Ok(())
    }

    async fn bootstrap(
        &self,
        root: &Path,
        args: &[&str],
    ) -> Result<std::process::ExitStatus, ConnectionError> {
        tokio::time::timeout(
            Duration::from_secs(10),
            self.command(root)
                .env("RELAY_AGENT", OWNER)
                .args(args)
                .status(),
        )
        .await
        .map_err(|_| FAILED)?
        .map_err(|_| FAILED)
    }

    fn command(&self, root: &Path) -> Command {
        let mut command = Command::new(&self.binary);
        command
            .env_clear()
            .env("RELAY_ROOT", root)
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // SAFETY: umask is async-signal-safe and this only runs in the child before exec.
        unsafe {
            command.pre_exec(|| {
                libc::umask(0o077);
                Ok(())
            });
        }
        command
    }
}

fn endpoint(port: u16) -> Result<Endpoint, ConnectionError> {
    Endpoint::parse(&format!("https://127.0.0.1:{port}/mcp"))
}

pub fn generate_owner_bearer() -> Result<Zeroizing<Vec<u8>>, ConnectionError> {
    let mut random = Zeroizing::new([0; 32]);
    // SAFETY: random is a writable 32-byte array for the duration of the call.
    if unsafe { SecRandomCopyBytes(kSecRandomDefault, random.len(), random.as_mut_ptr().cast()) }
        != 0
    {
        return Err(FAILED);
    }
    let mut token = Zeroizing::new(vec![0; 64]);
    HEXLOWER.encode_mut(&*random, &mut token);
    validate_token(&token)?;
    Ok(token)
}

fn read_leaf(path: &Path) -> Result<(Pin, i64), ConnectionError> {
    let pem = Zeroizing::new(read_private(path, 8192)?);
    let leaf = CertificateDer::from_pem_slice(&pem).map_err(|_| FAILED)?;
    let (_, parsed) = parse_x509_certificate(&leaf).map_err(|_| FAILED)?;
    Ok((
        Pin::for_leaf(&leaf)?,
        parsed.validity().not_after.timestamp(),
    ))
}

fn save_manifest(directory: &Path, manifest: &Manifest) -> Result<(), ConnectionError> {
    replace_private(
        &directory.join(MANIFEST),
        &serde_json::to_vec(manifest).map_err(|_| FAILED)?,
    )
}

fn read_mappings(path: &Path) -> Result<String, ConnectionError> {
    String::from_utf8(read_private(path, MAX_TOKENS)?).map_err(|_| FAILED)
}

pub(crate) fn owner_mapping(token: &[u8]) -> String {
    format!("{} {OWNER}", HEXLOWER.encode(&Sha512::digest(token)))
}

fn read_private(path: &Path, max: usize) -> Result<Vec<u8>, ConnectionError> {
    use std::io::Read;

    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| FAILED)?;
    check_private(&file, false).map_err(|_| FAILED)?;
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| FAILED)?;
    if bytes.len() > max {
        return Err(FAILED);
    }
    Ok(bytes)
}

fn replace_private(path: &Path, bytes: &[u8]) -> Result<(), ConnectionError> {
    let pending = path.with_extension("pending");
    match fs::remove_file(&pending) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err(FAILED),
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&pending)
        .map_err(|_| FAILED)?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&pending, path))
        .map_err(|_| FAILED)
}

fn private_metadata(path: &Path, directory: bool) -> io::Result<fs::Metadata> {
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK | if directory { libc::O_DIRECTORY } else { 0 };
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)?;
    check_private(&file, directory)
}

fn check_private(file: &File, directory: bool) -> io::Result<fs::Metadata> {
    let metadata = file.metadata()?;
    let valid = if directory {
        metadata.is_dir() && metadata.mode() & 0o7777 == 0o700
    } else {
        metadata.is_file() && metadata.nlink() == 1 && metadata.mode() & 0o7777 == 0o600
    };
    // SAFETY: geteuid has no arguments or preconditions.
    if !valid || metadata.uid() != unsafe { libc::geteuid() } {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    unsafe extern "C" {
        fn acl_get_fd(fd: libc::c_int) -> *mut libc::c_void;
        fn acl_free(acl: *mut libc::c_void) -> libc::c_int;
    }
    // SAFETY: the file owns a live descriptor, and this call owns any returned ACL.
    let acl = unsafe { acl_get_fd(file.as_raw_fd()) };
    if !acl.is_null() {
        unsafe { acl_free(acl) };
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    match io::Error::last_os_error().raw_os_error() {
        Some(libc::ENOENT | libc::EOPNOTSUPP) => Ok(metadata),
        _ => Err(io::ErrorKind::PermissionDenied.into()),
    }
}
