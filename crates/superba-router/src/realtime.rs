//! Voice over a WebSocket: `GET …/realtime` upgrades (the OpenAI Realtime
//! API) on the Codex and `/v1` paths, for a Codex app-server session with the
//! `websocket` transport and for other Realtime clients.
//!
//! The session goes to the first Krill member with its key, at the relay's
//! `/v1/realtime`, never over the domestic fast line (its edge refuses voice:
//! the CDN line of the same relay stands in, like for the hosted apps). It is
//! no Responses session: once the member upgraded, the bytes are copied both
//! ways unread, nothing is recorded, and the session stays on its line until
//! either side closes it. Lines fail over only before the upgrade. The
//! member's refusal (429: too many sessions, 402: no balance) reaches the
//! client with its text.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use bytes::Bytes;
use http::header::{
    CONNECTION, CONTENT_TYPE, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_EXTENSIONS, SEC_WEBSOCKET_KEY,
    SEC_WEBSOCKET_PROTOCOL, SEC_WEBSOCKET_VERSION, UPGRADE, USER_AGENT,
};
use http::{HeaderMap, HeaderValue, Request, Response, StatusCode};
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;
use tracing::Instrument;

use crate::forward::{describe_error, empty, failover_status, full, router_error, set_route};
use crate::hosted_apps::krill_lines;
use crate::limits::{Admission, ConnSlot};
use crate::state::{GaugeGuard, RespBody, Shared};

/// The relay's Realtime path.
const UPSTREAM_PATH: &str = "/v1/realtime";
/// Longest refusal passed on.
const MAX_REFUSAL: usize = 64 << 10;

/// True for the voice path below a router prefix. Codex appends `/realtime`
/// only to a base URL that ends in `/v1`: with `…/backend-api/codex` it opens
/// the session on the base URL itself.
pub(crate) fn is_voice(rest: &str) -> bool {
    matches!(rest.trim_end_matches('/'), "" | "/realtime")
}

/// The handshake's own headers with the member's key; every other header
/// (session and account ids, any credential) stays here.
fn handshake(src: &HeaderMap, auth: &HeaderValue) -> HeaderMap {
    let mut out = HeaderMap::new();
    for name in [
        SEC_WEBSOCKET_KEY,
        SEC_WEBSOCKET_VERSION,
        SEC_WEBSOCKET_EXTENSIONS,
        USER_AGENT,
    ] {
        for v in src.get_all(&name) {
            out.append(name.clone(), v.clone());
        }
    }
    // Browser clients put their key into another offered protocol.
    let offers_realtime = src.get_all(SEC_WEBSOCKET_PROTOCOL).iter().any(|v| {
        v.to_str()
            .is_ok_and(|v| v.split(',').any(|p| p.trim() == "realtime"))
    });
    if offers_realtime {
        out.insert(SEC_WEBSOCKET_PROTOCOL, HeaderValue::from_static("realtime"));
    }
    out.insert(CONNECTION, HeaderValue::from_static("Upgrade"));
    out.insert(UPGRADE, HeaderValue::from_static("websocket"));
    out.insert(http::header::AUTHORIZATION, auth.clone());
    out
}

/// Open the session on the member and join both sockets.
pub(crate) async fn proxy(
    shared: Arc<Shared>,
    mut req: Request<Incoming>,
    admission: Admission,
) -> Response<RespBody> {
    let generation = shared.current();
    let Some((index, lines)) = krill_lines(&generation, false) else {
        return router_error(
            StatusCode::NOT_FOUND,
            "realtime_unavailable",
            "voice needs a Krill provider in the router",
        );
    };
    let on_upgrade = hyper::upgrade::on(&mut req);
    let (parts, _) = req.into_parts();
    let conn_slot = parts.extensions.get::<ConnSlot>().cloned();
    let member = &generation.members[index];
    let mut failures = Vec::new();
    for (i, mut url) in lines {
        url.set_path(UPSTREAM_PATH);
        url.set_query(parts.uri.query());
        let label = generation.label(index, i);
        let sent = generation
            .ws
            .get(url)
            .headers(handshake(&parts.headers, &member.auth))
            .send()
            .await;
        let resp = match sent {
            Ok(r) => r,
            Err(e) => {
                failures.push(format!("{label}: {}", describe_error(&e)));
                continue;
            }
        };
        if let Some(reason) = failover_status(resp.status(), resp.headers()) {
            failures.push(format!("{label}: {reason}"));
            continue;
        }
        if resp.status() != StatusCode::SWITCHING_PROTOCOLS {
            return refused(resp, &label).await;
        }
        let mut headers = HeaderMap::new();
        for name in [
            SEC_WEBSOCKET_ACCEPT,
            SEC_WEBSOCKET_EXTENSIONS,
            SEC_WEBSOCKET_PROTOCOL,
        ] {
            for v in resp.headers().get_all(&name) {
                headers.append(name.clone(), v.clone());
            }
        }
        headers.insert(CONNECTION, HeaderValue::from_static("Upgrade"));
        headers.insert(UPGRADE, HeaderValue::from_static("websocket"));
        set_route(&mut headers, &label);
        let mut up = match resp.upgrade().await {
            Ok(io) => io,
            Err(e) => {
                failures.push(format!("{label}: upgrade failed: {}", e.without_url()));
                continue;
            }
        };
        shared.totals.websockets.fetch_add(1, Ordering::Relaxed);
        let span = tracing::info_span!("voice", route = %label);
        let shared = shared.clone();
        tokio::spawn(
            async move {
                // Held for the whole session, like a Responses WebSocket.
                let _held = (admission, conn_slot);
                let _gauge = GaugeGuard::new(shared.clone(), |t| &t.active_websockets);
                let mut stop = shared.shutdown.subscribe();
                let down = match on_upgrade.await {
                    Ok(d) => d,
                    Err(e) => {
                        tracing::debug!(error = %e, "downstream upgrade failed");
                        return;
                    }
                };
                let mut down = TokioIo::new(down);
                tokio::select! {
                    r = tokio::io::copy_bidirectional(&mut down, &mut up) => {
                        if let Err(e) = r {
                            tracing::debug!(error = %e, "voice session ended");
                        }
                    }
                    _ = stop.changed() => {}
                }
            }
            .instrument(span),
        );
        let mut out = Response::new(empty());
        *out.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
        *out.headers_mut() = headers;
        return out;
    }
    tracing::info!(failures = %failures.join("; "), "no line opened a voice session");
    router_error(
        StatusCode::BAD_GATEWAY,
        "realtime_unavailable",
        &format!("no line opened a voice session ({})", failures.join("; ")),
    )
}

/// The member's answer without an upgrade. Its 401/403 is about the member's
/// key, not the router token the client sent.
async fn refused(mut resp: reqwest::Response, label: &str) -> Response<RespBody> {
    let status = resp.status();
    let content_type = resp.headers().get(CONTENT_TYPE).cloned();
    let mut body = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        if body.len() + chunk.len() > MAX_REFUSAL {
            break;
        }
        body.extend_from_slice(&chunk);
    }
    let mut out = if status.is_client_error()
        && !matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
    {
        let mut out = Response::new(full(Bytes::from(body)));
        *out.status_mut() = status;
        if let Some(v) = content_type {
            out.headers_mut().insert(CONTENT_TYPE, v);
        }
        out
    } else {
        router_error(
            StatusCode::BAD_GATEWAY,
            "realtime_refused",
            &format!(
                "the Krill relay did not open a voice session (HTTP {})",
                status.as_u16()
            ),
        )
    };
    set_route(out.headers_mut(), label);
    out
}
