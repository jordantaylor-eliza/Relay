use std::os::{
    fd::AsRawFd,
    unix::fs::{MetadataExt, PermissionsExt},
};

use rcgen::KeyPair;
use relay_desktop::{
    MacKeychain, OwnerStore,
    pin::Pin,
    workspace::{AgentSetup, ParentPod, Workspace, generate_owner_bearer},
};
use rustls::pki_types::pem::PemObject;
use security_framework::{
    item::{ItemClass, ItemSearchOptions},
    os::macos::keychain::SecKeychain,
};
use tokio::io::AsyncWriteExt;

use super::*;

fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::new(dir.path().join("app"), relay_binary());
    (dir, workspace)
}

async fn create(workspace: &mut Workspace) -> Endpoint {
    workspace
        .create(ParentPod::new("project".into(), "First channel".into()).unwrap())
        .await
        .unwrap()
}

fn occupy(endpoint: &Endpoint) -> std::net::TcpListener {
    let url = reqwest::Url::parse(endpoint.as_str()).unwrap();
    std::net::TcpListener::bind(("127.0.0.1", url.port().unwrap())).unwrap()
}

fn as_agent(setup: &AgentSetup, token: &str) -> RelayClient {
    RelayClient::with_tls(
        setup.endpoint.clone(),
        token.as_bytes(),
        Pin::parse(&setup.spki_sha512).unwrap().tls().unwrap(),
    )
    .unwrap()
}

// Ticket 35 AC 8, integration
pub async fn relay_https_login_keychain_create_reconnect_rotate_and_remove() {
    const SERVICE: &str = "com.jordantaylor-eliza.relay.workspace-owner";
    let keychain = MacKeychain;
    let store = keychain.probe_owner_access().unwrap();
    assert_eq!(store, OwnerStore::Login);
    let login = SecKeychain::open(
        std::env::home_dir()
            .unwrap()
            .join("Library/Keychains/login.keychain-db"),
    )
    .unwrap();
    let (dir, mut original) = workspace();
    let parent = || ParentPod::new("project".into(), "First channel".into()).unwrap();
    let (_, listing, setup) = original
        .create_and_start(
            parent(),
            |endpoint| keychain.create_owner(endpoint, store),
            |endpoint| keychain.delete_owner(endpoint),
        )
        .await
        .unwrap();
    assert_eq!(listing.actor.as_str(), "relay-desktop-owner");
    original.stop().await;
    drop(original);

    let endpoint = &setup.endpoint;
    let mut item = ItemSearchOptions::new();
    item.keychains(&[login])
        .class(ItemClass::generic_password())
        .service(SERVICE)
        .account(endpoint.as_str())
        .load_attributes(true);
    let attributes = item.search().unwrap();
    assert_eq!(attributes.len(), 1);
    assert!(!attributes[0].simplify_dict().unwrap().contains_key("sync"));

    let mut reopened = Workspace::new(dir.path().join("app"), relay_binary());
    let token = keychain.owner(endpoint, &reopened).unwrap().unwrap();
    let (_, listing, reconnected) = reopened.start(&token, false).await.unwrap();
    assert_eq!(listing.pods.len(), 1);
    assert_eq!(reconnected.spki_sha512, setup.spki_sha512);
    let (_, _, rotated) = reopened.start(&token, true).await.unwrap();
    assert_ne!(rotated.spki_sha512, setup.spki_sha512);

    reopened.stop().await;
    keychain.delete_owner(endpoint).unwrap();
    reopened.remove().await.unwrap();
    assert!(keychain.owner(endpoint, &reopened).unwrap().is_none());
    assert!(reopened.saved().unwrap().is_none());

    let mut failed = None;
    let mut occupied = None;
    let result = reopened
        .create_and_start(
            parent(),
            |endpoint| {
                failed = Some(endpoint.clone());
                occupied = Some(occupy(endpoint));
                keychain.create_owner(endpoint, store)
            },
            |endpoint| keychain.delete_owner(endpoint),
        )
        .await;
    assert!(matches!(result, Err(ConnectionError::Workspace)));
    assert!(reopened.saved().unwrap().is_none());
    assert!(
        keychain
            .owner(&failed.unwrap(), &reopened)
            .unwrap()
            .is_none()
    );
}

// Ticket 35 AC 2 and 5, integration
pub async fn relay_https_failed_owner_save_allows_connect_and_remove() {
    let (dir, mut workspace) = workspace();
    let parent = ParentPod::new("project".into(), "First channel".into()).unwrap();
    let mut removed = false;
    let result = workspace
        .create_and_start(
            parent,
            |_| {
                assert!(dir.path().join("app/managed-workspace").exists());
                Err(ConnectionError::OwnerKeychain)
            },
            |_| {
                removed = true;
                Ok(())
            },
        )
        .await;
    assert!(matches!(result, Err(ConnectionError::OwnerKeychain)));
    assert!(workspace.saved().unwrap().is_none());
    assert!(!dir.path().join("app/managed-workspace").exists());
    assert!(removed);
    workspace.remove().await.unwrap();
    create(&mut workspace).await;
    workspace.remove().await.unwrap();
    assert!(workspace.saved().unwrap().is_none());

    let remote = dir.path().join("remote");
    create_pods(&remote).await;
    let client = serve(&remote).await;
    let remote = client.connect_as(TOKEN);
    remote.initialize().await.unwrap();
    assert_eq!(remote.list_pods().await.unwrap().actor.as_str(), "worker-1");
}

#[tokio::test]
async fn workspace_releases_lock_before_forked_child_exits() {
    for remove in [false, true] {
        let (dir, mut original) = workspace();
        create(&mut original).await;
        let (reader, writer) = std::io::pipe().unwrap();
        let (read_fd, write_fd) = (reader.as_raw_fd(), writer.as_raw_fd());
        // SAFETY: The child only makes async-signal-safe calls and exits without running Rust destructors.
        let pid = unsafe {
            let pid = libc::fork();
            if pid == 0 {
                libc::close(write_fd);
                let mut byte = 0_u8;
                libc::read(read_fd, (&mut byte as *mut u8).cast(), 1);
                libc::_exit(0);
            }
            pid
        };
        assert!(pid > 0, "fork failed: {}", std::io::Error::last_os_error());

        let mut replacement = Workspace::new(dir.path().join("app"), relay_binary());
        let blocked = replacement.remove().await;
        let released = if remove {
            original.remove().await
        } else {
            drop(original);
            Ok(())
        };
        let reacquired = replacement.remove().await;
        drop(writer);
        // SAFETY: pid is the positive PID of the child we just released via the pipe.
        assert_eq!(unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) }, pid);
        assert!(matches!(blocked, Err(ConnectionError::Workspace)));
        released.unwrap();
        assert!(reacquired.is_ok(), "remove={remove}: {reacquired:?}");
    }
}

// Ticket 35 AC 2, integration
pub async fn relay_https_bootstrap_creates_one_parent_and_resumes() {
    let (dir, mut original) = workspace();
    let endpoint = original
        .create(ParentPod::new("--project".into(), "--first channel".into()).unwrap())
        .await
        .unwrap();
    assert!(original.needs_owner().unwrap());
    let occupied = occupy(&endpoint);
    assert!(matches!(
        original.start(OWNER_TOKEN.as_bytes(), false).await,
        Err(ConnectionError::Workspace)
    ));
    assert!(!original.saved().unwrap().unwrap().1);
    drop(original);
    drop(occupied);

    let mut resumed = Workspace::new(dir.path().join("app"), relay_binary());
    assert_eq!(
        resumed.saved().unwrap().unwrap().0.as_str(),
        endpoint.as_str()
    );
    assert!(!resumed.needs_owner().unwrap());
    let (client, listing, setup) = resumed.start(OWNER_TOKEN.as_bytes(), false).await.unwrap();
    assert_eq!(setup.endpoint.as_str(), endpoint.as_str());
    assert_eq!(listing.actor.as_str(), "relay-desktop-owner");
    assert_eq!(
        serde_json::to_value(listing).unwrap()["pods"],
        json!([{"id":"--project","role":"owner","purpose":"--first channel"}])
    );
    let pod = "--project".to_owned().try_into().unwrap();
    assert_eq!(
        client.read_pod(&pod).await.unwrap().owner.as_str(),
        "relay-desktop-owner"
    );
    assert!(resumed.saved().unwrap().unwrap().1);
    assert!(matches!(
        resumed
            .create(ParentPod::new("other".into(), "Other channel".into()).unwrap())
            .await,
        Err(ConnectionError::WorkspaceExists)
    ));
    resumed.stop().await;
    let (_, listing, reconnected) = resumed.start(OWNER_TOKEN.as_bytes(), false).await.unwrap();
    assert_eq!(listing.pods.len(), 1);
    assert_eq!(reconnected.spki_sha512, setup.spki_sha512);

    resumed.stop().await;
    let root = dir.path().join("app/managed-workspace/root");
    fs::rename(&root, root.with_extension("original")).unwrap();
    fs::create_dir(&root).unwrap();
    fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(matches!(resumed.saved(), Err(ConnectionError::Workspace)));
}

// Ticket 35 AC 3, integration
pub async fn relay_https_bootstrap_bounds_listener_headers_and_files() {
    let (dir, mut workspace) = workspace();
    let endpoint = create(&mut workspace).await;
    let (_, _, setup) = workspace
        .start(OWNER_TOKEN.as_bytes(), false)
        .await
        .unwrap();
    let url = reqwest::Url::parse(endpoint.as_str()).unwrap();
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    let tcp = tokio::net::TcpStream::connect(("127.0.0.1", url.port().unwrap()))
        .await
        .unwrap();
    let tls = tokio_rustls::TlsConnector::from(Arc::new(
        Pin::parse(&setup.spki_sha512).unwrap().tls().unwrap(),
    ))
    .connect("127.0.0.1".try_into().unwrap(), tcp)
    .await
    .unwrap();
    let (_, negotiated) = tls.get_ref();
    assert_eq!(
        negotiated.protocol_version(),
        Some(rustls::ProtocolVersion::TLSv1_3)
    );
    assert_eq!(
        negotiated.negotiated_key_exchange_group().unwrap().name(),
        rustls::NamedGroup::X25519MLKEM768
    );
    drop(tls);
    let authority = format!("127.0.0.1:{}", url.port().unwrap());
    let host = authority.as_str();
    let origin = url.origin().ascii_serialization();
    let client = reqwest::Client::builder()
        .no_proxy()
        .http1_only()
        .tls_backend_preconfigured(Pin::parse(&setup.spki_sha512).unwrap().tls().unwrap())
        .build()
        .unwrap();
    for (host, origin, expected) in [
        (host, None, 200),
        (host, Some(origin.as_str()), 200),
        ("127.0.0.1", None, 403),
        ("localhost", None, 403),
        ("foreign.test", None, 403),
        (host, Some("https://foreign.test"), 403),
        (host, Some("null"), 403),
        (host, Some("https://127.0.0.1:0"), 403),
    ] {
        let mut request = client.post(url.clone()).header("Host", host);
        if let Some(origin) = origin {
            request = request.header("Origin", origin);
        }
        let status = request
            .bearer_auth(OWNER_TOKEN)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(
                json!({
                    "jsonrpc":"2.0","id":1,"method":"initialize","params":{
                        "protocolVersion":PROTOCOL,"capabilities":{},
                        "clientInfo":{"name":"onboarding-test","version":"1"}
                    }
                })
                .to_string(),
            )
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(status, expected);
    }
    fn private(path: &Path, uid: u32) {
        let metadata = fs::symlink_metadata(path).unwrap();
        assert_eq!(metadata.uid(), uid);
        if metadata.is_dir() {
            assert_eq!(metadata.mode() & 0o7777, 0o700, "{}", path.display());
            for entry in fs::read_dir(path).unwrap() {
                private(&entry.unwrap().path(), uid);
            }
        } else {
            assert!(metadata.is_file());
            assert_eq!(metadata.mode() & 0o7777, 0o600, "{}", path.display());
        }
    }
    private(
        &dir.path().join("app"),
        dir.path().metadata().unwrap().uid(),
    );
    let config = dir.path().join("app/managed-workspace");
    let rejected = Command::new(relay_binary())
        .env_remove("RELAY_AGENT")
        .arg("--root")
        .arg(config.join("root"))
        .args(["mcp", "--http", "--app-managed", "--bind", "0.0.0.0"])
        .arg("--token-file")
        .arg(config.join("tokens"))
        .arg("--tls-cert")
        .arg(config.join("tls.pem"))
        .arg("--tls-key")
        .arg(config.join("tls.pem"))
        .output()
        .await
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        str::from_utf8(&rejected.stderr)
            .unwrap()
            .contains("fixed loopback HTTPS")
    );
}

pub async fn relay_https_bootstrap_pins_named_leaf_and_rotates() {
    let (dir, mut workspace) = workspace();
    let endpoint = create(&mut workspace).await;
    let (_, _, initial) = workspace
        .start(OWNER_TOKEN.as_bytes(), false)
        .await
        .unwrap();
    let (_, _, rotated) = workspace.start(OWNER_TOKEN.as_bytes(), true).await.unwrap();
    assert_ne!(rotated.spki_sha512, initial.spki_sha512);
    assert!(matches!(
        as_agent(&initial, OWNER_TOKEN).initialize().await,
        Err(ConnectionError::Unreachable)
    ));

    workspace.stop().await;
    let leaf = dir.path().join("app/managed-workspace/tls.pem");
    let key_pem = fs::read_to_string(&leaf).unwrap();
    let key = KeyPair::from_pem(&key_pem).unwrap();
    let (_, rest) = key_pem.split_once("-----END PRIVATE KEY-----").unwrap();
    let original_leaf = CertificateDer::from_pem_slice(rest.as_bytes()).unwrap();
    assert_eq!(
        Pin::for_leaf(&original_leaf).unwrap().hex(),
        rotated.spki_sha512
    );

    let mut wrong = rcgen::CertificateParams::new(vec!["wrong.test".into()]).unwrap();
    let wrong_name = wrong.self_signed(&key).unwrap();
    assert_eq!(
        Pin::for_leaf(wrong_name.der()).unwrap().hex(),
        rotated.spki_sha512
    );
    fs::write(
        &leaf,
        format!("{}{}", key.serialize_pem(), wrong_name.pem()),
    )
    .unwrap();
    assert!(matches!(
        workspace.start(OWNER_TOKEN.as_bytes(), false).await,
        Err(ConnectionError::Unreachable)
    ));

    wrong.not_after = time::OffsetDateTime::now_utc() - time::Duration::days(1);
    fs::write(
        &leaf,
        format!(
            "{}{}",
            key.serialize_pem(),
            wrong.self_signed(&key).unwrap().pem()
        ),
    )
    .unwrap();
    let (_, _, renewed) = workspace
        .start(OWNER_TOKEN.as_bytes(), false)
        .await
        .unwrap();
    assert_ne!(renewed.spki_sha512, rotated.spki_sha512);
    workspace.remove().await.unwrap();
    assert!(!leaf.exists());
    assert!(workspace.saved().unwrap().is_none());
    assert!(
        tokio::net::TcpStream::connect(
            reqwest::Url::parse(endpoint.as_str())
                .unwrap()
                .socket_addrs(|| None)
                .unwrap()
                .as_slice()
        )
        .await
        .is_err()
    );

    let pending = create(&mut workspace).await;
    let occupied = occupy(&pending);
    assert!(
        workspace
            .start(OWNER_TOKEN.as_bytes(), false)
            .await
            .is_err()
    );
    assert!(leaf.is_file());
    workspace.remove().await.unwrap();
    assert!(!leaf.exists());
    assert!(workspace.saved().unwrap().is_none());
    drop(occupied);
}

pub async fn relay_https_bootstrap_keeps_credentials_private() {
    let (dir, mut workspace) = workspace();
    create(&mut workspace).await;
    let token = generate_owner_bearer().unwrap();
    assert_eq!(HEXLOWER.decode(&token).unwrap().len(), 32);
    assert!(*token != *generate_owner_bearer().unwrap());
    let (_, _, setup) = workspace.start(&token, false).await.unwrap();
    let mappings = fs::read(dir.path().join("app/managed-workspace/tokens")).unwrap();
    assert_eq!(
        mappings,
        format!(
            "{} relay-desktop-owner\n",
            HEXLOWER.encode(&Sha512::digest(&token))
        )
        .into_bytes()
    );
    let instructions = serde_json::to_value(&setup).unwrap();
    assert_eq!(
        instructions,
        json!({
            "endpoint": setup.endpoint.as_str(), "spkiSha512": setup.spki_sha512, "pod": "project"
        })
    );
    let process = Command::new("/bin/ps")
        .args(["-axo", "args"])
        .output()
        .await
        .unwrap();
    assert!(
        !process
            .stdout
            .windows(token.len())
            .any(|bytes| bytes == *token)
    );
    let agent = "visitor".parse().unwrap();
    assert!(matches!(
        workspace.provision(agent, &token),
        Err(ConnectionError::AgentCredentialConflict)
    ));
    assert!(matches!(
        workspace.provision("relay-desktop-owner".parse().unwrap(), TOKEN.as_bytes()),
        Err(ConnectionError::InvalidWorkspace)
    ));
    assert!(matches!(
        workspace.start(UNKNOWN_TOKEN.as_bytes(), false).await,
        Err(ConnectionError::Authentication)
    ));
}

pub async fn relay_https_onboarding_join_requires_approval() {
    let (dir, mut workspace) = workspace();
    create(&mut workspace).await;
    workspace
        .start(OWNER_TOKEN.as_bytes(), false)
        .await
        .unwrap();
    for (actor, token) in [("visitor", TOKEN), ("outsider", OUTSIDER_TOKEN)] {
        workspace
            .provision(actor.parse().unwrap(), token.as_bytes())
            .unwrap();
    }
    let (owner, _, setup) = workspace
        .start(OWNER_TOKEN.as_bytes(), false)
        .await
        .unwrap();
    assert!(matches!(
        as_agent(&setup, UNKNOWN_TOKEN).initialize().await,
        Err(ConnectionError::Authentication)
    ));
    let visitor = as_agent(&setup, TOKEN);
    visitor.initialize().await.unwrap();
    let no_pods = visitor.list_pods().await.unwrap();
    assert_eq!(no_pods.actor.as_str(), "visitor");
    assert!(no_pods.pods.is_empty());

    let pod = "project".to_owned().try_into().unwrap();
    let request = Uuid::new_v4();
    assert!(
        visitor
            .write_join_request(
                &no_pods.actor,
                JoinWrite {
                    pod: "missing".to_owned().try_into().unwrap(),
                    id: request,
                    action: JoinAction::Request {},
                }
            )
            .await
            .is_err()
    );
    assert!(visitor.read_pod(&pod).await.is_err());

    let join = |pin: &str| {
        let mut command = Command::new(relay_binary());
        command
            .env_remove("RELAY_ROOT")
            .env_remove("RELAY_AGENT")
            .args([
                "--json",
                "join",
                "project",
                "--endpoint",
                setup.endpoint.as_str(),
                "--spki-sha512",
                pin,
                "--id",
                &request.to_string(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command.spawn().unwrap()
    };
    let cli = |mut process: Child| async move {
        process
            .stdin
            .take()
            .unwrap()
            .write_all(TOKEN.as_bytes())
            .await
            .unwrap();
        process.wait_with_output().await.unwrap()
    };
    let wrong = cli(join(&"00".repeat(64))).await;
    assert!(!wrong.status.success());
    let pending = cli(join(&setup.spki_sha512)).await;
    assert!(
        pending.status.success(),
        "{}",
        String::from_utf8_lossy(&pending.stderr)
    );
    let json: Value = serde_json::from_slice(&pending.stdout).unwrap();
    assert_eq!(json["state"]["status"], "pending");
    assert_eq!(json["requester"], "visitor");
    assert!(visitor.list_pods().await.unwrap().pods.is_empty());
    assert!(visitor.read_pod(&pod).await.is_err());

    let outsider = as_agent(&setup, OUTSIDER_TOKEN);
    assert_eq!(
        outsider.list_pods().await.unwrap().actor.as_str(),
        "outsider"
    );
    assert!(
        outsider
            .list_join_requests(&"outsider".parse().unwrap(), None)
            .await
            .unwrap()
            .is_empty()
    );
    let bearer = dir.path().join("agent.bearer");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&bearer)
        .unwrap()
        .write_all(TOKEN.as_bytes())
        .unwrap();
    let mut bridge = Command::new(relay_binary())
        .env_remove("RELAY_ROOT")
        .env_remove("RELAY_AGENT")
        .args([
            "mcp",
            "--connect",
            setup.endpoint.as_str(),
            "--spki-sha512",
            &setup.spki_sha512,
            "--bearer-file",
        ])
        .arg(&bearer)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = bridge.stdin.take().unwrap();
    let mut stdout = BufReader::new(bridge.stdout.take().unwrap()).lines();
    for request in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":PROTOCOL,"capabilities":{},
            "clientInfo":{"name":"onboarding-bridge","version":"1"}
        }}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    ] {
        stdin
            .write_all(format!("{request}\n").as_bytes())
            .await
            .unwrap();
    }
    let _: Value = serde_json::from_str(&stdout.next_line().await.unwrap().unwrap()).unwrap();
    let mut bridge_pods = async |id| {
        let request = json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
            "params":{"name":"pod_list","arguments":{}}});
        stdin
            .write_all(format!("{request}\n").as_bytes())
            .await
            .unwrap();
        let result: Value =
            serde_json::from_str(&stdout.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(result["id"], id);
        serde_json::from_str::<Value>(result["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap()
    };
    assert_eq!(bridge_pods(2).await, json!({"actor":"visitor","pods":[]}));

    let owner_id = "relay-desktop-owner".parse().unwrap();
    assert_eq!(
        owner
            .list_join_requests(&owner_id, Some(&pod))
            .await
            .unwrap()
            .len(),
        1
    );
    owner
        .write_join_request(
            &owner_id,
            JoinWrite {
                pod: pod.clone(),
                id: request,
                action: JoinAction::Approve {
                    role: JoinRole::Worker,
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(visitor.list_pods().await.unwrap().pods.len(), 1);
    assert!(visitor.read_pod(&pod).await.is_ok());
    assert!(outsider.read_pod(&pod).await.is_err());

    let listing = bridge_pods(3).await;
    assert_eq!(listing["actor"], "visitor");
    assert_eq!(listing["pods"][0]["id"], "project");
    drop(stdin);
    assert!(bridge.wait().await.unwrap().success());
}
