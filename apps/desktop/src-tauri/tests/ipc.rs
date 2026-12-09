use relay_desktop::{configure, navigation_allowed};
use serde_json::json;
use tauri::{
    WebviewWindow, WebviewWindowBuilder,
    ipc::{CallbackFn, InvokeBody, InvokeResponseBody},
    test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder},
    webview::InvokeRequest,
};

fn invoke(
    webview: &WebviewWindow<MockRuntime>,
    origin: &str,
    command: &str,
) -> Result<InvokeResponseBody, serde_json::Value> {
    invoke_with(webview, origin, command, json!({}))
}

fn invoke_with(
    webview: &WebviewWindow<MockRuntime>,
    origin: &str,
    command: &str,
    args: serde_json::Value,
) -> Result<InvokeResponseBody, serde_json::Value> {
    get_ipc_response(
        webview,
        InvokeRequest {
            cmd: command.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: origin.parse().unwrap(),
            body: InvokeBody::Json(args),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        },
    )
}

// Tickets 15, 28, 29, 32, and 33 AC 4, and 35 AC 5, functional through the compiled app ACL.
#[test]
fn production_ipc_is_main_webview_only() {
    let mut app = configure(mock_builder())
        .build(tauri::generate_context!())
        .unwrap();
    #[allow(deprecated)]
    app.run_iteration(|_, _| {});
    let main = tauri::Manager::get_webview_window(&app, "main").unwrap();
    let other = WebviewWindowBuilder::new(&app, "other", Default::default())
        .build()
        .unwrap();
    let bundled = "tauri://localhost/";
    let remote = "https://relay.test/mcp";
    let capability: serde_json::Value =
        serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
    assert_eq!(capability["webviews"], json!(["main"]));
    assert!(capability.get("windows").is_none());
    assert!(capability.get("remote").is_none());
    let release = tauri::Manager::config(&app);
    let csp = release.app.security.csp.as_ref().unwrap().to_string();
    assert!(csp.contains("connect-src ipc:"));
    assert!(csp.contains("frame-src 'none'"));
    assert!(csp.contains("font-src 'self';"));
    assert!(!csp.contains("http"));
    assert!(!csp.contains("unsafe-inline"));

    assert!(invoke_with(&main, bundled, "disconnect", json!({"endpoint": remote})).is_ok());
    assert_eq!(
        invoke_with(
            &main,
            bundled,
            "create_workspace",
            json!({"name": "project/child", "purpose": "First channel"})
        )
        .unwrap_err(),
        "invalidWorkspace"
    );
    for command in ["read_pod", "read_thread"] {
        assert_eq!(
            invoke_with(
                &main,
                bundled,
                command,
                json!({"pod": "project/child", "sessionId": "40c4e936-c310-4f40-a73c-ddecca82e0d2"})
            )
            .unwrap_err(),
            "disconnected"
        );
    }
    let write = |fields| {
        json!({
            "request": {"sessionId": "40c4e936-c310-4f40-a73c-ddecca82e0d2", "input": fields}
        })
    };
    let id = "f39592a0-782b-4972-abf0-83c6dfe88508";
    for (command, args) in [
        ("rotate_workspace_certificate", json!({"sessionId": id})),
        (
            "provision_workspace_agent",
            json!({"sessionId": id, "agent": "visitor", "token": "unused"}),
        ),
    ] {
        assert_eq!(
            invoke_with(&main, bundled, command, args).unwrap_err(),
            "disconnected"
        );
    }
    for scope in [json!(null), json!("project/child")] {
        assert_eq!(
            invoke_with(&main, bundled, "list_join_requests", write(scope)).unwrap_err(),
            "disconnected"
        );
    }
    for action in [
        json!({"kind": "request"}),
        json!({"kind": "withdraw"}),
        json!({"kind": "approve", "role": "worker"}),
        json!({"kind": "deny", "reason": "Try again later"}),
    ] {
        assert_eq!(
            invoke_with(
                &main,
                bundled,
                "write_join_request",
                write(json!({"pod": "project/child", "id": id, "action": action}))
            )
            .unwrap_err(),
            "disconnected"
        );
    }
    assert_eq!(
        invoke_with(&main, bundled, "write_join_request",
            write(json!({"pod": "project/child", "id": id, "action": {"kind": "approve", "role": "worker", "actor": "owner"}}))).unwrap_err(),
        "invalidWrite"
    );
    for (command, input) in [
        ("owner_pending_counts", json!(null)),
        ("project_join_targets", json!("project")),
        (
            "approve_project",
            json!({"parent":"project","requests":[{"pod":"project/child","id":id}]}),
        ),
        (
            "request_project_join",
            json!({"parent":"project","request":{"pod":"project/child","id":id}}),
        ),
    ] {
        assert_eq!(
            invoke_with(&main, bundled, command, write(input)).unwrap_err(),
            "disconnected"
        );
    }
    for (command, input) in [
        ("owner_pending_counts", json!({"actor":"owner"})),
        (
            "project_join_targets",
            json!({"pod":"project","actor":"owner"}),
        ),
        (
            "approve_project",
            json!({"parent":"project","requests":[{"pod":"project/child","id":id,"role":"subpod_owner"}]}),
        ),
        (
            "request_project_join",
            json!({"parent":"project","request":{"pod":"project/child","id":id},"actor":"owner"}),
        ),
    ] {
        assert_eq!(
            invoke_with(&main, bundled, command, write(input)).unwrap_err(),
            "invalidWrite"
        );
    }
    for (command, input) in [
        (
            "send",
            json!({"pod":"project/child","id":id,"to":["owner"],"body":"Hello"}),
        ),
        (
            "reply",
            json!({"pod":"project/child","id":id,"parent":id,"to":["owner"],"body":"Hello"}),
        ),
        (
            "steer",
            json!({"pod":"project/child","id":id,"stream":"build","body":"Hello"}),
        ),
        (
            "handoff",
            json!({"pod":"project/child","id":id,"stream":"build","to":["owner"],"body":"Hello"}),
        ),
        ("claim", json!({"pod":"project/child","id":id})),
        (
            "grant_worker",
            json!({"pod":"project/child","agent":"worker"}),
        ),
        (
            "revoke_worker",
            json!({"pod":"project/child","agent":"worker"}),
        ),
    ] {
        assert_eq!(
            invoke_with(&main, bundled, command, write(input)).unwrap_err(),
            "disconnected"
        );
    }
    assert_eq!(
        invoke_with(
            &main,
            bundled,
            "send",
            write(json!({
                "pod":"project/child","id":id,"to":["owner"],"body":"Hello","from":"owner"
            }))
        )
        .unwrap_err(),
        "invalidWrite"
    );
    for (command, input) in [
        (
            "handoff",
            json!({"pod":"project/child","id":id,"stream":"build","all":true,"body":"Hello","from":"owner"}),
        ),
        (
            "claim",
            json!({"pod":"project/child","id":id,"recipient":"owner"}),
        ),
        (
            "claim",
            json!({"pod":"project/child","id":id,"claimer":"owner"}),
        ),
        ("claim", json!({"pod":"project/child","id":id,"ttl":1})),
        ("claim", json!({"id":id})),
    ] {
        assert_eq!(
            invoke_with(&main, bundled, command, write(input)).unwrap_err(),
            "invalidWrite"
        );
    }
    for command in [
        "connect",
        "connection_status",
        "disconnect",
        "forget_connection",
        "list_pods",
        "read_pod",
        "read_thread",
        "open_update_page",
        "open_agent_setup",
        "create_workspace",
        "rotate_workspace_certificate",
        "provision_workspace_agent",
        "remove_workspace",
        "send",
        "reply",
        "steer",
        "handoff",
        "claim",
        "grant_worker",
        "revoke_worker",
        "list_join_requests",
        "write_join_request",
        "owner_pending_counts",
        "approve_project",
        "project_join_targets",
        "request_project_join",
        "redeem_invite",
    ] {
        for (webview, url) in [(&other, bundled), (&main, remote)] {
            let error = invoke(webview, url, command).expect_err("IPC denied");
            assert!(
                error.as_str().unwrap().contains("not allowed"),
                "{command}: {error}"
            );
        }
        #[cfg(feature = "custom-protocol")]
        assert!(invoke(&main, "http://127.0.0.1:1420/", command).is_err());
    }
    for command in [
        "plugin:window|close",
        "plugin:event|listen",
        "read_inbox",
        "pod_inboxes",
        "generic_mcp",
        "get_token",
    ] {
        assert!(invoke(&main, bundled, command).is_err(), "{command}");
    }

    assert!(navigation_allowed(&bundled.parse().unwrap(), None));
    for url in [
        remote,
        "http://127.0.0.1:1420",
        "tauri://localhost/unknown",
        "tauri://localhost/?remote",
        "tauri://localhost:90/",
        "file:///tmp/index.html",
        "about:blank",
        "data:text/html,remote",
    ] {
        assert!(!navigation_allowed(&url.parse().unwrap(), None), "{url}");
    }
}
