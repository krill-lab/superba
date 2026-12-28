//! # superba-router
//!
//! Superba's opt-in local smart router (v2 decision 6): a per-user background
//! service on `127.0.0.1` that local Codex uses with a router-scoped personal access token. It forwards
//! each request to one of its members — Krill lines and custom OpenAI-compatible
//! sites, each with its own API key — and fails over across lines and members
//! before the first response byte. Remote hosts and the official ChatGPT login are
//! never routed through it.
//!
//! ## Contract with Codex (router mode, verified in the router spike)
//!
//! | File | Value |
//! |---|---|
//! | `config.toml` | `model_provider = "openai"`, `openai_base_url = "http://127.0.0.1:<port>/backend-api/codex"`, `chatgpt_base_url = "https://127.0.0.1:<port>/backend-api/"` |
//! | `auth.json` | `{"personal_access_token":"<router token>","OPENAI_API_KEY":"<router token>"}` |
//!
//! The router requires the router token and replaces `Authorization` with the
//! chosen member's own key; Codex's credential never reaches a member, and a
//! Krill key never reaches a custom site. The local account endpoints supply a
//! stable router identity; workspace discovery uses loopback TLS. Only Codex
//! trusts its certificate through `CODEX_CA_CERTIFICATE` (existing custom roots
//! are preserved); `CODEX_AUTHAPI_BASE_URL` points at the same local port.
//! Separately managed WSL homes currently use the API-key form.
//!
//! ## Behaviour
//!
//! - **Stickiness** ([`sticky`]): by the `session-id` header (then `thread-id`,
//!   `x-client-request-id`) with a 2 h idle TTL; the member changes only on
//!   failover and stays changed.
//! - **Failover** ([`select`], `proxy`): one attempt per candidate, only before
//!   any byte reached Codex, only on connect/TLS errors, resets before headers,
//!   502/503/504 or an edge interception. Never on 4xx (401/403/429 included) or
//!   500. No time-to-first-byte timeout. A broken stream aborts the downstream
//!   response (Codex re-sends) and marks the line suspect.
//! - **Catalogs**: bounded TTL/ETag cache with single-flight per version/query,
//!   Retry-After backoff on upstream 429 and stale successful catalogs when allowed;
//!   upstream JSON including `service_tiers` stays intact.
//! - **Streaming**: SSE and every other body pass through unbuffered; request
//!   bodies retain their bytes (`zstd` included) unless private uploads are
//!   removed, a member maps the model name ([`model_map`]), or the router
//!   zstd-compresses a body Codex sent uncompressed ([`transport`]).
//! - **Transports per line** ([`transport`]): Responses request bodies are
//!   zstd-compressed for lines not known to refuse zstd (`tuning.
//!   upstream_compression`; `probed`: only lines the probe confirmed), sent again
//!   uncompressed (and remembered) when a line refuses one; WebSocket
//!   handshakes skip lines that answered 426. HTTP turns are never upgraded to
//!   an upstream WebSocket (see [`transport`] for why).
//! - **WebSocket**: pinned per connection; failover only at the handshake.
//!   Native Responses frames always pass through the bounded relay (plain
//!   frames; the member's leg may use per-message deflate below it,
//!   `ws_deflate`) so private uploads are removed even without stats.
//! - **Remote compaction** ([`compaction`]): a compacted conversation goes
//!   only to the member that made its `compaction` item (no failover to
//!   members that cannot read it); compaction requests and compacted
//!   conversations of unknown origin skip members marked as not supporting
//!   remote compaction. Bodies pass through untouched.
//! - **Ciphertexts another provider made** ([`cipher`]): a request a member
//!   refuses with `invalid_encrypted_content` (reasoning, sub-agent messages,
//!   encrypted tool outputs made elsewhere) is sent again once without exactly
//!   what it cannot read, and later requests to it leave those items out
//!   before they leave.
//! - **Health** ([`health`]): passive breakers with exponential backoff plus
//!   unauthenticated probes of half-open lines.
//! - **Local budget** ([`limits`]): bounded concurrent requests / WebSocket
//!   sessions and inbound connections sized from the open-file limit, a capped
//!   upstream pool; a local shortage (every admission in use, or "too many open
//!   files") is answered 503 `local_router_busy` and never counted against a
//!   line.
//! - **ChatGPT backend side calls** (`local_backend`): in PAT router mode
//!   Codex and the ChatGPT app send the router their plugin service
//!   (`/backend-api/ps/*`, the hosted apps MCP server), usage, analytics,
//!   telemetry, profile and settings calls. The router answers them itself
//!   (minimal valid JSON or ChatGPT's 404) and never forwards them; below
//!   `/backend-api/codex` only model traffic goes to members. The admin
//!   status counts them per route.
//! - **Hosted apps** (`hosted_apps`): when the address carries the backend
//!   token, the hosted apps MCP server and its plugin entries (Sound) are
//!   relayed to the first Krill member with its key; a tool call is sent once.
//!   So are dictation (`/transcribe`), the file uploads of hosted tools and
//!   the video MCP server.
//! - **Voice** (`realtime`): OpenAI Realtime WebSockets are joined to the first
//!   Krill member's `/v1/realtime`, unread.
//! - **Admin API** (`/_superba/v1/*`, per-instance token in `runtime.json`):
//!   status and metrics ([`status`]), reload, probe, shutdown; [`client`] calls it.
//! - **Request log and stats line** ([`stats`], [`store`]; only while the
//!   configuration has a `stats` section): one row per Responses request in
//!   `usage.sqlite3` (numbers only, never headers or bodies), the
//!   optional reply stats line, and the strip of earlier stats lines from every
//!   outgoing request. WebSocket `response.create` frames and events use the
//!   same optional recording and stats-line logic.
//! - **Claude Code** ([`claude`]): Anthropic Messages under `/claude/v1/*` on
//!   the same port, passed through to members with an Anthropic endpoint, with
//!   the same failover, stickiness, health, limits, request log and stats line.
//! - **The other coding tools** ([`openai`]): OpenAI Responses and Chat
//!   Completions under `/openai/v1/*` on the same port (dsh, opencode, pi,
//!   ZCode, WorkBuddy), passed through to the members that serve the
//!   protocol, with the same machinery; each tool has its own harness token
//!   ([`harness`]).
//! - **Logging**: never keys, tokens, bodies, thread ids or query strings.
//!
//! ## Files
//!
//! See [`paths::RouterPaths`]: `config.json` (no secret), `secrets.json` (0600:
//! router token + member keys), `runtime.json` (0600: pid, port, admin token).
//!
//! ## Diagnostics
//!
//! [`doctor`] gathers the program, service, configuration, port and log facts
//! behind `spb router doctor`; a start that fails names the service manager's
//! view and the last log lines instead of a bare timeout.

#![warn(missing_docs)]

pub mod cipher;
pub mod claude;
pub mod client;
pub mod compaction;
pub mod compaction_proxy;
pub mod config;
pub mod doctor;
pub mod firewall;
pub mod gemini;
pub mod harness;
pub mod health;
pub mod limits;
pub mod manager;
pub mod members;
pub mod merged_catalog;
pub mod model_map;
pub mod official;
pub mod openai;
pub mod outage;
pub mod paths;
pub mod port;
pub mod runtime;
pub mod select;
pub mod service;
pub mod stats;
pub mod status;
pub mod sticky;
pub mod store;
pub mod tls;
pub mod token;
pub mod translate;
pub mod transport;
pub mod watchdog;

mod account;
mod admin;
mod catalog;
mod forward;
mod hosted_apps;
mod local_backend;
mod probe;
mod proxy;
mod realtime;
mod server;
mod state;
mod ws;
mod ws_catalog;
mod ws_deflate;
mod ws_relay;

pub use admin::{ADMIN_PREFIX, VERSION};
pub use claude::ClaudeConfig;
pub use config::{
    LineConfig, MemberConfig, MemberKind, ROUTER_BASE_PATH, RouterConfig, RouterSecrets, Tuning,
    UpstreamCompression,
};
pub use forward::ROUTE_HEADER;
pub use health::LineState;
pub use hosted_apps::VIDEO_MCP_PATH;
pub use openai::OpenAiConfig;
pub use paths::RouterPaths;
pub use runtime::RuntimeInfo;
pub use server::{RouterServer, ShutdownHandle};
pub use stats::{PriceConfig, StatsConfig, StatsLineConfig};
pub use status::{
    HealthReply, LocalProblem, LocalStatus, RouteEvent, RouteEventKind, RouterStatus,
};
pub use store::Reader;
