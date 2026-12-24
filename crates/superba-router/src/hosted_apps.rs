//! The hosted apps of a Krill member (Sound), relayed with the member's key.
//!
//! Codex's hosted apps MCP server is `<chatgpt_base_url>/ps/mcp`, and Codex
//! sends its credential there only on chatgpt.com hosts: anywhere else the
//! request carries no `Authorization`. The router adds the member's key, so
//! the request itself must prove that it comes from this user's Codex. The
//! proof is in the address: `chatgpt_base_url` is
//! `https://127.0.0.1:<port>/<backend token>/backend-api/`, where the backend
//! token ([`crate::token::backend_token`]) is derived from the router token
//! (and does not reveal it). Another local user, or a web page posting to
//! `127.0.0.1`, does not know it: without it nothing is relayed and
//! [`crate::local_backend`] answers as before.
//!
//! - **One member**: the first Krill member, whatever serves the model turn.
//!   Generated sounds and their quota belong to that member's key, so its
//!   lines may fail over but another member is never asked.
//! - **`tools/call` is sent once**: it spends quota. Another line is tried
//!   only when the request cannot have reached the relay (no connection, or
//!   the edge intercepted it). Reads try the next line on any failure.
//! - **Never over the domestic fast line**: its edge answers `/v1/sound/*`
//!   with an empty 200, and the relay builds a sound's link from the host the
//!   call came in on, so the quota would be spent on a link that opens
//!   nothing. The CDN line of the same relay stands in for it.
//! - **No Sound on the member** (404/405, an old relay, no answer): reads get
//!   the local answers (no plugins, no tools), so Codex starts as before.
//! - Pings, notifications and unknown methods are answered here. Codex tries
//!   `server/discover` first and falls back to `initialize` only on -32601.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::{Bytes, BytesMut};
use http::header::{ACCEPT, CACHE_CONTROL, CONTENT_TYPE, USER_AGENT};
use http::{HeaderMap, HeaderValue, Method, Request, Response, StatusCode, Uri};
use http_body_util::{BodyExt, Limited};
use hyper::body::Incoming;
use serde_json::{Value, json};
use url::Url;

use crate::MemberKind;
use superba_core::catalog::{KRILL_ORIGIN_CDN, KRILL_ORIGIN_CN_FAST, krill_current_origin};
use superba_core::codex::EDGE_BLOCK_HEADER;

use crate::forward::{describe_error, failover_status, full, set_route};
use crate::local_backend::{self, Route};
use crate::state::{Generation, RespBody, Shared, lock};
use crate::token;

/// Time for a read over all lines (Codex waits for these at its start).
const READ_TIMEOUT: Duration = Duration::from_secs(12);
/// Time for a tool call; the relay answers a long generation as pending.
const CALL_TIMEOUT: Duration = Duration::from_secs(200);
/// Largest request and answer relayed.
const MAX_REQUEST: usize = 1 << 20;
const MAX_ANSWER: usize = 8 << 20;
/// Longest upstream error text shown to the model.
const MAX_ERROR_CHARS: usize = 300;

/// MCP methods relayed; every other one is answered locally.
const RELAYED_METHODS: &[&str] = &[
    "initialize",
    "tools/list",
    "tools/call",
    "resources/list",
    "resources/templates/list",
    "resources/read",
];

/// Marks a request whose address carried the backend token.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hosted;

/// Take a valid backend token off the request path and mark the request.
/// Any other path is left alone (a wrong token then answers 404).
pub(crate) fn unwrap_address(router_token: &[u8], req: &mut Request<Incoming>) {
    let Some(rest) = strip(router_token, req.uri().path()) else {
        return;
    };
    let target = match req.uri().query() {
        Some(q) => format!("{rest}?{q}"),
        None => rest.to_owned(),
    };
    if let Ok(uri) = target.parse::<Uri>() {
        *req.uri_mut() = uri;
        req.extensions_mut().insert(Hosted);
    }
}

fn strip<'a>(router_token: &[u8], path: &'a str) -> Option<&'a str> {
    let rest = path.strip_prefix('/')?;
    if !rest.starts_with(token::BACKEND_TOKEN_PREFIX) {
        return None;
    }
    let (presented, _) = rest.split_once('/')?;
    let expected = token::backend_token(router_token);
    token::constant_time_eq(expected.as_bytes(), presented.as_bytes())
        .then(|| &rest[presented.len()..])
}

/// How a call is relayed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    Mcp,
    Read,
}

/// The relayed call `path` is, if any.
fn call(method: &Method, path: &str) -> Option<Call> {
    let p = path.strip_prefix("/backend-api")?.trim_end_matches('/');
    if method == Method::POST {
        return match p {
            "/ps/mcp" => Some(Call::Mcp),
            "/ps/apps/batch" => Some(Call::Read),
            _ => None,
        };
    }
    if method != Method::GET {
        return None;
    }
    let plain = |id: &str| {
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    };
    let known = matches!(
        p,
        "/ps/plugins/installed" | "/ps/plugins/list" | "/connectors/directory/list"
    ) || p
        .strip_prefix("/ps/plugins/canonical-app/")
        .is_some_and(plain)
        || p.strip_prefix("/ps/plugins/")
            .is_some_and(|id| id.starts_with("plugin_") && plain(id));
    known.then_some(Call::Read)
}

/// True when the router relays this (marked) request.
pub(crate) fn relays(req: &Request<Incoming>) -> bool {
    req.extensions().get::<Hosted>().is_some() && call(req.method(), req.uri().path()).is_some()
}

/// Relay `req`, or give the local answer `route` when the member has none.
pub(crate) async fn answer(
    shared: &Arc<Shared>,
    req: Request<Incoming>,
    route: Route,
) -> Response<RespBody> {
    let (parts, body) = req.into_parts();
    let Some(kind) = call(&parts.method, parts.uri.path()) else {
        return local_backend::reply(shared, &parts, Bytes::new(), route);
    };
    let body = match Limited::new(body, MAX_REQUEST).collect().await {
        Ok(b) => b.to_bytes(),
        // Not a message of ours: answered like an unreadable one.
        Err(_) => return local_backend::reply(shared, &parts, Bytes::new(), route),
    };
    let message = match kind {
        Call::Mcp => match serde_json::from_slice::<Value>(&body) {
            Ok(m) if relayed_message(&m) => Some(m),
            _ => return local_backend::reply(shared, &parts, body, route),
        },
        Call::Read => None,
    };
    let once = message
        .as_ref()
        .is_some_and(|m| m["method"].as_str() == Some("tools/call"));
    let generation = shared.current();
    let limit = if once { CALL_TIMEOUT } else { READ_TIMEOUT };
    let outcome = match tokio::time::timeout(limit, send(&generation, &parts, &body, once)).await {
        Ok(o) => o,
        Err(_) => Outcome::Failed {
            reason: "no answer in time".into(),
            reached: true,
        },
    };
    let failure = match outcome {
        Outcome::Answer(a) => match usable(&a, message.is_some()) {
            true => return relayed(a),
            false => Failure::of_answer(&a),
        },
        Outcome::Failed { reason, reached } => Failure { reason, reached },
        Outcome::NoMember => Failure {
            reason: "no Krill provider is a member of the router".into(),
            reached: false,
        },
    };
    tracing::info!(
        route = route.label,
        reason = %failure.reason,
        "the hosted apps of the Krill provider did not answer"
    );
    match message {
        // Never hide a failed call behind an empty answer.
        Some(m) if once || m["method"].as_str() == Some("resources/read") => {
            call_error(&m, &failure, once)
        }
        _ => local_backend::reply(shared, &parts, body, route),
    }
}

/// A JSON-RPC request the member answers.
fn relayed_message(m: &Value) -> bool {
    m.get("id").is_some_and(|id| !id.is_null())
        && m["method"]
            .as_str()
            .is_some_and(|name| RELAYED_METHODS.contains(&name))
}

struct Answer {
    status: StatusCode,
    content_type: Option<HeaderValue>,
    body: Bytes,
    label: String,
}

enum Outcome {
    Answer(Answer),
    Failed { reason: String, reached: bool },
    NoMember,
}

struct Failure {
    reason: String,
    /// The relay may have received the request.
    reached: bool,
}

impl Failure {
    fn of_answer(a: &Answer) -> Self {
        let detail = serde_json::from_slice::<Value>(&a.body)
            .ok()
            .and_then(|v| {
                [&v["error"]["message"], &v["message"], &v["detail"]]
                    .into_iter()
                    .find_map(|t| t.as_str().map(str::to_owned))
            })
            .map(|t| t.chars().take(MAX_ERROR_CHARS).collect::<String>());
        Failure {
            reason: match detail {
                Some(t) => format!("HTTP {}: {t}", a.status.as_u16()),
                None => format!("HTTP {}", a.status.as_u16()),
            },
            // A 4xx is a refusal; a 5xx may come after the work started.
            reached: !a.status.is_client_error(),
        }
    }
}

/// An answer to pass on: JSON (or an event stream) with 200, or for MCP a
/// JSON-RPC message with any status.
fn usable(a: &Answer, mcp: bool) -> bool {
    let sse = a
        .content_type
        .as_ref()
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream"));
    if mcp && sse {
        return a.status == StatusCode::OK;
    }
    match serde_json::from_slice::<Value>(&a.body) {
        Ok(v) if mcp => v.get("jsonrpc").is_some(),
        Ok(_) => a.status == StatusCode::OK,
        Err(_) => false,
    }
}

fn relayed(a: Answer) -> Response<RespBody> {
    let mut resp = Response::new(full(a.body));
    let headers = resp.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        a.content_type
            .unwrap_or(HeaderValue::from_static("application/json")),
    );
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    set_route(headers, &a.label);
    resp
}

/// A failed call as a JSON-RPC error the model can read.
fn call_error(message: &Value, failure: &Failure, once: bool) -> Response<RespBody> {
    let mut text = format!("The Krill relay did not run this: {}", failure.reason);
    if once && failure.reached {
        text = format!(
            "No result from the Krill relay ({}). The sound may still have been generated and \
             counted: look at the list of generations before generating it again.",
            failure.reason
        );
    }
    let body = json!({
        "jsonrpc": "2.0",
        "id": message["id"],
        "error": {"code": -32000, "message": text},
    });
    let mut resp = Response::new(full(Bytes::from(body.to_string())));
    let headers = resp.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    set_route(headers, local_backend::LOCAL_ROUTE);
    resp
}

/// Only what the MCP transport and the plugin service need: Codex's other
/// headers (and any credential) stay here.
fn request_headers(src: &HeaderMap, auth: &HeaderValue) -> HeaderMap {
    let mut out = HeaderMap::new();
    for (name, value) in src {
        let n = name.as_str();
        if name == ACCEPT
            || name == CONTENT_TYPE
            || name == USER_AGENT
            || (n.starts_with("mcp-") && n != "mcp-session-id")
        {
            out.append(name.clone(), value.clone());
        }
    }
    out.insert(http::header::AUTHORIZATION, auth.clone());
    out
}

/// The line's address, or the CDN line's for the domestic fast line.
fn sound_line(base: &Url) -> Url {
    if krill_current_origin(&base.origin().ascii_serialization()) == Some(KRILL_ORIGIN_CN_FAST)
        && let Ok(cdn) = Url::parse(KRILL_ORIGIN_CDN)
    {
        return cdn;
    }
    base.clone()
}

async fn send(
    generation: &Generation,
    parts: &http::request::Parts,
    body: &Bytes,
    once: bool,
) -> Outcome {
    let Some((index, member)) = generation.members.iter().enumerate().find(|(_, m)| {
        m.cfg.kind == MemberKind::Krill && generation.config.serves_codex(&m.cfg.id)
    }) else {
        return Outcome::NoMember;
    };
    let now = Instant::now();
    let mut lines: Vec<usize> = (0..member.lines.len()).collect();
    // Stable: the preferred line first, lines known to be down last.
    lines.sort_by_key(|i| !lock(&member.lines[*i].health).is_available(now));
    let mut last = Outcome::NoMember;
    let mut asked = Vec::new();
    for i in lines {
        // The hosted apps live beside the Codex path, on the line's origin.
        let mut url = sound_line(&member.lines[i].cfg.base_url);
        if asked.contains(&url.origin()) {
            continue;
        }
        asked.push(url.origin());
        url.set_path(parts.uri.path());
        url.set_query(parts.uri.query());
        let sent = generation
            .http
            .request(parts.method.clone(), url)
            .headers(request_headers(&parts.headers, &member.auth))
            .body(body.clone())
            .send()
            .await;
        let resp = match sent {
            Ok(r) => r,
            Err(e) => {
                let reached = !e.is_connect();
                last = Outcome::Failed {
                    reason: describe_error(&e),
                    reached,
                };
                if once && reached {
                    return last;
                }
                continue;
            }
        };
        let status = resp.status();
        let headers = resp.headers().clone();
        if let Some(reason) = failover_status(status, &headers) {
            let reached = !headers.contains_key(EDGE_BLOCK_HEADER);
            last = Outcome::Failed { reason, reached };
            if once && reached {
                return last;
            }
            continue;
        }
        match read(resp).await {
            Ok(body) => {
                return Outcome::Answer(Answer {
                    status,
                    content_type: headers.get(CONTENT_TYPE).cloned(),
                    body,
                    label: generation.label(index, i),
                });
            }
            Err(reason) => {
                last = Outcome::Failed {
                    reason,
                    reached: true,
                };
                if once {
                    return last;
                }
            }
        }
    }
    last
}

async fn read(mut resp: reqwest::Response) -> Result<Bytes, String> {
    let mut out = BytesMut::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| describe_error(&e))? {
        if out.len() + chunk.len() > MAX_ANSWER {
            return Err("the answer is too large".into());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out.freeze())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_domestic_fast_line_is_replaced_by_the_cdn_line() {
        let host = |u: &str| {
            sound_line(&Url::parse(u).unwrap())
                .host_str()
                .map(str::to_owned)
        };
        for cn in [
            "https://api-slb.kbsfdxc.net/backend-api/codex",
            "https://api-slb.krill-code.net/backend-api/codex",
        ] {
            assert_eq!(host(cn).as_deref(), Some("api.kbsfdxc.com"));
        }
        for same in ["api.kbsfdxc.net", "api.kbsfdxc.com", "relay.example.com"] {
            assert_eq!(
                host(&format!("https://{same}/backend-api/codex")).as_deref(),
                Some(same)
            );
        }
    }

    #[test]
    fn only_the_hosted_app_calls_are_relayed() {
        let get = |p: &str| call(&Method::GET, p);
        let post = |p: &str| call(&Method::POST, p);
        assert_eq!(post("/backend-api/ps/mcp"), Some(Call::Mcp));
        assert_eq!(post("/backend-api/ps/apps/batch"), Some(Call::Read));
        for p in [
            "/backend-api/ps/plugins/installed",
            "/backend-api/ps/plugins/list",
            "/backend-api/ps/plugins/plugin_connector_1p_3b7a",
            "/backend-api/ps/plugins/canonical-app/connector_openai_audiogen",
            "/backend-api/connectors/directory/list",
        ] {
            assert_eq!(get(p), Some(Call::Read), "{p}");
        }
        for p in [
            "/backend-api/ps/mcp",
            "/backend-api/ps/plugins/search",
            "/backend-api/ps/plugins/plugin_a/../../wham/usage",
            "/backend-api/ps/plugins/plugin_%2e%2e",
            "/backend-api/ps/plugins/canonical-app/a/b",
            "/backend-api/ps/plugins/canonical-app/",
            "/backend-api/wham/usage",
            "/backend-api/me",
            "/ps/plugins/installed",
        ] {
            assert_eq!(get(p), None, "{p}");
        }
        assert_eq!(call(&Method::DELETE, "/backend-api/ps/mcp"), None);
    }

    #[test]
    fn only_the_right_token_opens_the_address() {
        let t = token::backend_token(b"router");
        assert_eq!(
            strip(b"router", &format!("/{t}/backend-api/ps/mcp")),
            Some("/backend-api/ps/mcp")
        );
        assert_eq!(strip(b"other", &format!("/{t}/backend-api/ps/mcp")), None);
        assert_eq!(strip(b"router", &format!("/{t}")), None);
        assert_eq!(strip(b"router", "/backend-api/ps/mcp"), None);
        assert!(!t.contains("router"));
    }
}
