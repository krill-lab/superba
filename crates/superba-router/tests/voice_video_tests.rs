//! Dictation, hosted file uploads, the video MCP server and voice sessions
//! relayed to a Krill member.

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use superba_router::{MemberConfig, MemberKind, token};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

fn krill(base: url::Url) -> MemberConfig {
    member("krill", MemberKind::Krill, false, vec![line("a", base)])
}

fn hosted(router: &Router, path: &str) -> String {
    let t = token::backend_token(ROUTER_TOKEN.as_bytes());
    router.url(&format!("/{t}{path}"))
}

fn relay() -> Mode {
    Mode::PathReply(Arc::new(|path, _, body| {
        if path.ends_with("/transcribe") {
            return match body.len() {
                n if n < 20 => (400, json!({"detail": {"code": "audio_too_short"}})),
                n => (200, json!({"text": format!("{n} bytes")})),
            };
        }
        if path.ends_with("/files") {
            return (
                200,
                json!({"file_id": "file_1", "upload_url": "https://up"}),
            );
        }
        if path.ends_with("/files/file_1/uploaded") {
            return (200, json!({"status": "success"}));
        }
        if path == "/v1/mcp/video" {
            let m: Value = serde_json::from_slice(body).unwrap();
            return (
                200,
                json!({"jsonrpc": "2.0", "id": m["id"], "result": {"tools": [{"name": "video_view"}]}}),
            );
        }
        (404, json!({"detail": "Not Found"}))
    }))
}

async fn send(router: &Router, url: String, body: Vec<u8>) -> (u16, Value) {
    let resp = router
        .http
        .post(url)
        .header("content-type", "multipart/form-data; boundary=x")
        .header("chatgpt-account-id", "stay")
        .body(body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn dictation_goes_to_the_member_with_its_key_and_keeps_its_refusals() {
    let up = upstream(relay()).await;
    // The first line is down: a dictation may be asked again.
    let m = member(
        "krill",
        MemberKind::Krill,
        false,
        vec![
            line("down", dead_base()),
            line("a", up.base("/backend-api/codex")),
        ],
    );
    let router = start(test_config(vec![m])).await;
    // Larger than an MCP message may be.
    let (status, said) = send(
        &router,
        hosted(&router, "/backend-api/transcribe"),
        vec![7; 3 << 20],
    )
    .await;
    assert_eq!((status, &said["text"]), (200, &json!("3145728 bytes")));
    let (status, short) = send(
        &router,
        hosted(&router, "/backend-api/transcribe"),
        vec![7; 3],
    )
    .await;
    assert_eq!(
        (status, &short["detail"]["code"]),
        (400, &json!("audio_too_short"))
    );
    for s in up.seen() {
        assert_eq!(s.path, "/backend-api/transcribe");
        assert_eq!(
            s.headers["authorization"],
            format!("Bearer {}", key_of("krill"))
        );
        assert_eq!(s.headers["content-type"], "multipart/form-data; boundary=x");
        assert!(!s.headers.contains_key("chatgpt-account-id"));
    }

    // Without the backend token nothing leaves this computer.
    let hits = up.hits();
    let (status, _) = send(&router, router.url("/backend-api/transcribe"), vec![7; 99]).await;
    assert_eq!((status, up.hits()), (404, hits));
    // The member's 401 is not this computer's sign-in.
    up.set(Mode::Json(401, r#"{"detail":"bad key"}"#));
    let (status, _) = send(
        &router,
        hosted(&router, "/backend-api/transcribe"),
        vec![7; 99],
    )
    .await;
    assert_eq!(status, 502);
}

#[tokio::test]
async fn dictation_without_a_krill_member_stays_local() {
    let up = upstream(relay()).await;
    let m = member(
        "other",
        MemberKind::Compatible,
        false,
        vec![line("a", up.base("/v1"))],
    );
    let router = start(test_config(vec![m])).await;
    let (status, _) = send(
        &router,
        hosted(&router, "/backend-api/transcribe"),
        vec![7; 99],
    )
    .await;
    assert_eq!((status, up.hits()), (404, 0));
}

#[tokio::test]
async fn only_the_files_of_hosted_tools_are_relayed() {
    let up = upstream(relay()).await;
    let router = start(test_config(vec![krill(up.base("/backend-api/codex"))])).await;
    let files = hosted(&router, "/backend-api/files");
    let own = json!({"file_name": "a.txt", "file_size": 3}).to_string();
    assert_eq!(send(&router, files.clone(), own.into()).await.0, 404);
    assert_eq!(up.hits(), 0);
    let tool =
        json!({"file_name": "a.mp4", "file_size": 3, "codex_connector_id": "video"}).to_string();
    assert_eq!(
        send(&router, files, tool.into()).await.1["file_id"],
        "file_1"
    );
    let done = hosted(&router, "/backend-api/files/file_1/uploaded");
    assert_eq!(
        send(&router, done, b"{}".to_vec()).await.1["status"],
        "success"
    );
    let odd = hosted(&router, "/backend-api/files/a%2Fb/uploaded");
    assert_eq!(send(&router, odd, b"{}".to_vec()).await.0, 404);
    assert_eq!(up.hits(), 2);
}

#[tokio::test]
async fn the_video_mcp_server_needs_the_backend_token() {
    let up = upstream(relay()).await;
    let router = start(test_config(vec![krill(up.base("/backend-api/codex"))])).await;
    let base = url::Url::parse(&router.url("/backend-api/codex")).unwrap();
    let url = token::video_mcp_url(ROUTER_TOKEN.as_bytes(), &base);
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}).to_string();
    let (_, tools) = send(&router, url.to_string(), list.clone().into()).await;
    assert_eq!(tools["result"]["tools"][0]["name"], "video_view");
    assert_eq!(up.seen()[0].path, "/v1/mcp/video");
    // No event stream to open.
    assert_eq!(router.http.get(url).send().await.unwrap().status(), 405);
    let (status, _) = send(&router, router.url("/v1/mcp/video"), list.clone().into()).await;
    assert_eq!((status, up.hits()), (401, 1));
    // A relay without it: a server without tools.
    up.set(Mode::Json(404, "{}"));
    let base = token::video_mcp_url(ROUTER_TOKEN.as_bytes(), &base);
    let (status, none) = send(&router, base.to_string(), list.into()).await;
    assert_eq!((status, &none["result"]["tools"]), (200, &json!([])));
}

/// A Realtime server: records each handshake, echoes messages.
async fn voice() -> (url::Url, Arc<Mutex<Vec<(String, http::HeaderMap)>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        while let Ok((io, _)) = listener.accept().await {
            let log = log.clone();
            tokio::spawn(async move {
                #[allow(clippy::result_large_err)]
                let note = |req: &http::Request<()>, resp| {
                    log.lock()
                        .unwrap()
                        .push((req.uri().to_string(), req.headers().clone()));
                    if req.uri().query() == Some("model=busy") {
                        let mut no =
                            http::Response::new(Some("{\"error\":\"3 sessions\"}".to_owned()));
                        *no.status_mut() = http::StatusCode::TOO_MANY_REQUESTS;
                        return Err(no);
                    }
                    Ok(resp)
                };
                let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(io, note).await else {
                    return;
                };
                while let Some(Ok(m)) = ws.next().await {
                    if m.is_text() && ws.send(m).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    let base = url::Url::parse(&format!("http://{addr}/backend-api/codex")).unwrap();
    (base, seen)
}

fn call(router: &Router, path: &str, key: &str) -> http::Request<()> {
    let mut req = format!("ws://{}{path}", router.addr)
        .into_client_request()
        .unwrap();
    let h = req.headers_mut();
    h.insert("authorization", format!("Bearer {key}").parse().unwrap());
    h.insert("x-session-id", "stay".parse().unwrap());
    req
}

#[tokio::test]
async fn a_voice_session_is_joined_to_the_members_realtime_api() {
    let (base, seen) = voice().await;
    let m = member(
        "krill",
        MemberKind::Krill,
        false,
        vec![line("down", dead_base()), line("a", base)],
    );
    let router = start(test_config(vec![m])).await;
    for path in [
        "/v1/realtime?model=gpt-realtime-2",
        "/backend-api/codex/realtime?model=gpt-realtime-2",
        // Where Codex 0.180 opens it with this base URL.
        "/backend-api/codex?model=gpt-realtime-2",
    ] {
        let (mut ws, _) = tokio_tungstenite::connect_async(call(&router, path, ROUTER_TOKEN))
            .await
            .unwrap();
        // Not a Responses frame: passed on as it is.
        let text = r#"{"type":"input_audio_buffer.append","audio":"AAAA"}"#;
        ws.send(Message::text(text)).await.unwrap();
        assert_eq!(ws.next().await.unwrap().unwrap(), Message::text(text));
        ws.close(None).await.unwrap();
        while let Some(Ok(_)) = ws.next().await {}
    }
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        for (uri, headers) in seen.iter() {
            assert_eq!(uri, "/v1/realtime?model=gpt-realtime-2");
            assert_eq!(
                headers["authorization"],
                format!("Bearer {}", key_of("krill"))
            );
            assert!(!headers.contains_key("x-session-id"));
        }
    }
    // The member's refusal is readable; a wrong token never leaves.
    let status = |r: Result<_, WsError>| match r {
        Err(WsError::Http(resp)) => resp.status().as_u16(),
        Err(e) => panic!("{e}"),
        Ok(_) => 101,
    };
    let busy =
        tokio_tungstenite::connect_async(call(&router, "/v1/realtime?model=busy", ROUTER_TOKEN))
            .await;
    assert_eq!(status(busy), 429);
    let wrong = tokio_tungstenite::connect_async(call(&router, "/v1/realtime", "sbr_wrong")).await;
    assert_eq!(status(wrong), 401);
    assert_eq!(seen.lock().unwrap().len(), 4);
}
