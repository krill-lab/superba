//! The hosted apps (Sound) of a Krill member behind the backend address.

mod common;

use std::sync::Arc;

use common::*;
use serde_json::{Value, json};
use superba_router::{MemberKind, ROUTE_HEADER, token};

fn krill(up: &Upstream) -> superba_router::MemberConfig {
    member(
        "krill",
        MemberKind::Krill,
        false,
        vec![line("a", up.base("/backend-api/codex"))],
    )
}

fn backend(router: &Router, path: &str) -> String {
    let t = token::backend_token(ROUTER_TOKEN.as_bytes());
    router.url(&format!("/{t}/backend-api{path}"))
}

fn rpc(method: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": 3, "method": method,
           "params": {"name": "sound.generate_audio", "arguments": {"seconds": 3}}})
}

async fn mcp(router: &Router, message: &Value) -> (String, Value) {
    let resp = router
        .http
        .post(backend(router, "/ps/mcp"))
        .header("mcp-protocol-version", "2025-06-18")
        .header("x-codex-secretish", "stay")
        .json(message)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let route = resp.headers()[ROUTE_HEADER].to_str().unwrap().to_owned();
    (route, resp.json().await.unwrap())
}

fn sound() -> Mode {
    Mode::PathReply(Arc::new(|path, _, body| {
        if path.ends_with("/ps/mcp") {
            let m: Value = serde_json::from_slice(body).unwrap();
            let result = match m["method"].as_str().unwrap() {
                "tools/list" => json!({"tools": [{"name": "sound.generate_audio"}]}),
                _ => json!({"ok": m["method"]}),
            };
            return (
                200,
                json!({"jsonrpc": "2.0", "id": m["id"], "result": result}),
            );
        }
        if path.contains("/ps/plugins/installed") {
            return (200, json!({"plugins": [{"name": "audiogen"}]}));
        }
        (404, json!({"detail": "Not Found"}))
    }))
}

#[tokio::test]
async fn sound_is_relayed_with_the_members_key_and_no_other_header() {
    let up = upstream(sound()).await;
    let router = start(test_config(vec![krill(&up)])).await;

    let (route, tools) = mcp(&router, &rpc("tools/list")).await;
    assert_ne!(route, "local");
    assert_eq!(tools["result"]["tools"][0]["name"], "sound.generate_audio");
    let (_, called) = mcp(&router, &rpc("tools/call")).await;
    assert_eq!(called["result"]["ok"], "tools/call");
    let installed: Value = router
        .http
        .get(backend(&router, "/ps/plugins/installed?limit=200"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(installed["plugins"][0]["name"], "audiogen");

    let seen = up.seen();
    assert_eq!(seen.len(), 3);
    for s in &seen {
        assert_eq!(
            s.headers["authorization"],
            format!("Bearer {}", key_of("krill"))
        );
        assert!(!s.headers.contains_key("x-codex-secretish"));
        assert!(!s.path.contains("sbb_"), "{}", s.path);
    }
    assert_eq!(seen[0].headers["mcp-protocol-version"], "2025-06-18");
}

#[tokio::test]
async fn without_the_backend_token_nothing_is_relayed() {
    let up = upstream(sound()).await;
    let router = start(test_config(vec![krill(&up)])).await;
    let plain: Value = router
        .http
        .post(router.url("/backend-api/ps/mcp"))
        .json(&rpc("tools/list"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(plain["result"]["tools"], json!([]));
    let wrong = token::backend_token(b"someone else");
    let resp = router
        .http
        .post(router.url(&format!("/{wrong}/backend-api/ps/mcp")))
        .json(&rpc("tools/call"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
    // The backend token is no credential for model traffic.
    let t = token::backend_token(ROUTER_TOKEN.as_bytes());
    for bearer in [None, Some(&t)] {
        let mut rb = router.http.post(backend(&router, "/codex/responses"));
        if let Some(b) = bearer {
            rb = rb.bearer_auth(b);
        }
        assert_eq!(rb.body("{}").send().await.unwrap().status(), 401);
    }
    assert_eq!(up.hits(), 0);
}

#[tokio::test]
async fn a_member_without_sound_leaves_codex_as_before() {
    let up = upstream(Mode::Json(404, r#"{"detail":"Not Found"}"#)).await;
    let router = start(test_config(vec![krill(&up)])).await;
    let (route, init) = mcp(&router, &rpc("initialize")).await;
    assert_eq!(route, "local");
    assert_eq!(init["result"]["serverInfo"]["name"], "superba-local-router");
    let (_, tools) = mcp(&router, &rpc("tools/list")).await;
    assert_eq!(tools["result"]["tools"], json!([]));
    let (_, call) = mcp(&router, &rpc("tools/call")).await;
    assert!(call["error"]["message"].as_str().unwrap().contains("404"));
    // Codex falls back to initialize only on this code.
    let before = up.hits();
    let (_, discover) = mcp(&router, &rpc("server/discover")).await;
    assert_eq!(discover["error"]["code"], -32601);
    assert_eq!(up.hits(), before);
}

#[tokio::test]
async fn a_tool_call_is_sent_once_and_moves_on_only_when_it_was_not_delivered() {
    let good = upstream(sound()).await;
    let two = |first| {
        member(
            "krill",
            MemberKind::Krill,
            false,
            vec![line("a", first), line("b", good.base("/backend-api/codex"))],
        )
    };
    // Delivered, then no answer: the sound may exist.
    let router = start(test_config(vec![two(resetter().await)])).await;
    let (_, lost) = mcp(&router, &rpc("tools/call")).await;
    assert!(
        lost["error"]["message"]
            .as_str()
            .unwrap()
            .contains("list of generations"),
        "{lost}"
    );
    assert_eq!(good.hits(), 0);
    // A read may be asked again.
    let (_, tools) = mcp(&router, &rpc("tools/list")).await;
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 1);
    assert_eq!(good.hits(), 1);
    // Never connected: the next line gets the call.
    let router = start(test_config(vec![two(dead_base())])).await;
    let (_, called) = mcp(&router, &rpc("tools/call")).await;
    assert_eq!(called["result"]["ok"], "tools/call");
    assert_eq!(good.hits(), 2);
    // 502: the relay may have started.
    let bad = upstream(Mode::Json(502, "{}")).await;
    let router = start(test_config(vec![two(bad.base("/backend-api/codex"))])).await;
    let (_, failed) = mcp(&router, &rpc("tools/call")).await;
    assert!(failed["error"].is_object());
    assert_eq!((bad.hits(), good.hits()), (1, 2));
}

#[tokio::test]
async fn a_custom_site_never_gets_the_hosted_app_calls() {
    let custom = upstream(sound()).await;
    let up = upstream(sound()).await;
    let site = member(
        "site",
        MemberKind::Compatible,
        false,
        vec![line("s", custom.base("/v1"))],
    );
    let router = start(test_config(vec![site.clone(), krill(&up)])).await;
    mcp(&router, &rpc("tools/list")).await;
    assert_eq!((custom.hits(), up.hits()), (0, 1));
    let router = start(test_config(vec![site])).await;
    let (route, tools) = mcp(&router, &rpc("tools/list")).await;
    assert_eq!(route, "local");
    assert_eq!(tools["result"]["tools"], json!([]));
    assert_eq!(custom.hits(), 0);
}
