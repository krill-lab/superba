//! `POST /gemini/v1beta/models/{model}:countTokens`: the upstream's own count
//! when the member has a native Gemini endpoint that supports it, else a local
//! estimate. A member answering 404 / 405 / 501 is estimated locally for a day.
//! Not recorded in the request log (no model generation request).

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::request::Parts;
use http::{Response, StatusCode};
use serde_json::{Value, json};
use url::Url;

use crate::claude::error::json_response;
use crate::claude::estimate::text_tokens;
use crate::claude::route::Target;
use crate::state::{RespBody, Shared, lock};
use crate::translate::ir::Protocol;
use crate::translate::routing;

/// How long a missing `:countTokens` endpoint is remembered per member.
const NO_COUNT_FOR: Duration = Duration::from_secs(24 * 60 * 60);
/// One count request may take this long.
const COUNT_TIMEOUT: Duration = Duration::from_secs(20);
/// Tokens counted for one inline image.
const IMAGE_TOKENS: u64 = 1_600;
/// Tokens counted for one non-image binary / file attachment.
const DOCUMENT_TOKENS: u64 = 3_000;
/// Overhead per content turn.
const CONTENT_TOKENS: u64 = 4;

fn count_url(base: &Url, model: &str) -> Url {
    let mut u = base.clone();
    if let Ok(mut segments) = u.path_segments_mut() {
        segments.pop_if_empty().push("models").push(&format!(
            "{}:countTokens",
            model.trim_start_matches("models/")
        ));
    }
    u.set_query(None);
    u
}

fn part_tokens(part: &Value) -> u64 {
    let Some(obj) = part.as_object() else {
        return part.as_str().map(text_tokens).unwrap_or(0);
    };
    let mut n = 0;
    if let Some(t) = obj.get("text").and_then(Value::as_str) {
        n += text_tokens(t);
    }
    if let Some(inline) = obj.get("inlineData").or_else(|| obj.get("inline_data")) {
        let mime = inline
            .get("mimeType")
            .or_else(|| inline.get("mime_type"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        n += if mime.starts_with("image/") {
            IMAGE_TOKENS
        } else {
            DOCUMENT_TOKENS
        };
    }
    if obj
        .get("fileData")
        .or_else(|| obj.get("file_data"))
        .is_some()
    {
        n += DOCUMENT_TOKENS;
    }
    if let Some(fc) = obj.get("functionCall").or_else(|| obj.get("function_call")) {
        n += text_tokens(&fc.to_string());
    }
    if let Some(fr) = obj
        .get("functionResponse")
        .or_else(|| obj.get("function_response"))
    {
        n += text_tokens(&fr.to_string());
    }
    n
}

fn content_tokens(content: Option<&Value>) -> u64 {
    let Some(c) = content else { return 0 };
    if let Some(parts) = c.get("parts").and_then(Value::as_array) {
        return parts.iter().map(part_tokens).sum();
    }
    if let Some(s) = c.as_str() {
        return text_tokens(s);
    }
    0
}

/// Estimated total tokens of a Gemini `:countTokens` request body (supports
/// both top-level `contents` and the `generateContentRequest` wrapper).
pub(crate) fn estimate_tokens(req: &Value) -> u64 {
    let body = req
        .get("generateContentRequest")
        .filter(|v| v.is_object())
        .unwrap_or(req);
    let mut n = content_tokens(
        body.get("systemInstruction")
            .or_else(|| body.get("system_instruction")),
    );
    for c in body
        .get("contents")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        n += CONTENT_TOKENS + content_tokens(Some(c));
    }
    for t in body
        .get("tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        n += text_tokens(&t.to_string());
    }
    n.max(1)
}

fn estimated(req: &Value) -> Response<RespBody> {
    json_response(
        StatusCode::OK,
        &json!({"totalTokens": estimate_tokens(req)}),
    )
}

/// Answer a Gemini `:countTokens` request.
pub(super) async fn count(
    shared: &Arc<Shared>,
    parts: &Parts,
    raw: Bytes,
    req: &Value,
    targets: &[Target],
) -> Response<RespBody> {
    let generation = shared.current();
    let Some(target) = targets.first() else {
        return estimated(req);
    };
    let member = &generation.members[target.member];
    let id = member.cfg.id.clone();
    let protocol = generation.config.upstream_protocol(&id, Protocol::Gemini);
    let remembered = lock(&shared.gemini_no_count)
        .get(&id)
        .is_some_and(|until| Instant::now() < *until);
    if protocol != Some(Protocol::Gemini) || remembered {
        return estimated(req);
    }
    let failover = generation.config.tuning.failover_enabled;
    let lines = if failover { member.lines.len() } else { 1 };
    for (li, line) in member.lines.iter().enumerate().take(lines) {
        if failover && !lock(&line.health).is_available(Instant::now()) {
            continue;
        }
        let Some(base) = routing::base(&generation.config, target.member, li, Protocol::Gemini)
        else {
            continue;
        };
        let url = count_url(&base, &target.model);
        let sent = generation
            .http
            .post(url)
            .headers(routing::headers(
                &parts.headers,
                &generation,
                target.member,
                Protocol::Gemini,
            ))
            .timeout(COUNT_TIMEOUT)
            .body(raw.clone())
            .send()
            .await;
        let Ok(resp) = sent else { continue };
        let status = resp.status();
        if status.is_success() {
            if let Ok(bytes) = resp.bytes().await
                && let Ok(v) = serde_json::from_slice::<Value>(&bytes)
                && v.get("totalTokens").is_some()
            {
                return json_response(StatusCode::OK, &v);
            }
            return estimated(req);
        }
        if matches!(status.as_u16(), 404 | 405 | 501) {
            lock(&shared.gemini_no_count).insert(id, Instant::now() + NO_COUNT_FOR);
        }
        return estimated(req);
    }
    estimated(req)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_direct_and_wrapped_gemini_requests() {
        let direct = json!({
            "systemInstruction": {"parts": [{"text": "You are helpful."}]},
            "contents": [
                {"role": "user", "parts": [{"text": "hello world"}]},
                {"role": "user", "parts": [{"inlineData": {"mimeType": "image/png", "data": "AA=="}}]}
            ],
            "tools": [{"functionDeclarations": [{"name": "read_file"}]}]
        });
        let wrapped = json!({"generateContentRequest": direct.clone()});
        let n = estimate_tokens(&direct);
        assert!(n >= IMAGE_TOKENS, "expected image cost, got {n}");
        assert_eq!(estimate_tokens(&wrapped), n);
        assert_eq!(estimate_tokens(&json!({})), 1);
    }

    #[test]
    fn count_url_strips_models_prefix_and_query() {
        let base = Url::parse("https://example.test/v1beta").unwrap();
        assert_eq!(
            count_url(&base, "models/gemini-2.5-pro").as_str(),
            "https://example.test/v1beta/models/gemini-2.5-pro:countTokens"
        );
    }
}
