//! Shared server state: the current configuration generation (members, lines,
//! health, stickiness, HTTP clients), totals and the event ring.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use http::HeaderValue;
use http_body_util::combinators::UnsyncBoxBody;
use superba_core::{Error, Result, Secret};

use crate::config::{LineConfig, MemberConfig, RouterConfig, RouterSecrets};
use crate::health::{BreakerPolicy, LineHealth};
use crate::limits::{Budget, Limits, Place};
use crate::paths::RouterPaths;
use crate::select::Topology;
use crate::stats::hub::StatsHub;
use crate::status::{RouteEvent, RouteEventKind};
use crate::sticky::StickyTable;

/// Boxed error of response bodies.
pub(crate) type BoxError = Box<dyn std::error::Error + Send + Sync>;
/// Response body type of every handler.
pub(crate) type RespBody = UnsyncBoxBody<Bytes, BoxError>;

/// Number of routing events kept for the status page.
const EVENT_RING: usize = 64;

/// Lock a mutex, recovering from poisoning (state stays usable after a panic in
/// another task; every critical section leaves it consistent).
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Unix milliseconds now.
pub(crate) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Per-line counters.
#[derive(Debug, Default)]
pub(crate) struct LineCounters {
    pub requests: AtomicU64,
    pub failovers_away: AtomicU64,
    pub broken_streams: AtomicU64,
    pub websockets: AtomicU64,
    pub active_websockets: AtomicU64,
}

/// One line at run time.
#[derive(Debug)]
pub(crate) struct LineRt {
    pub cfg: LineConfig,
    pub health: Mutex<LineHealth>,
    pub counters: LineCounters,
    /// A health probe is in flight.
    pub probing: AtomicBool,
}

/// One member at run time.
pub(crate) struct MemberRt {
    pub cfg: MemberConfig,
    /// `Authorization: Bearer <member key>` (marked sensitive).
    pub auth: HeaderValue,
    pub lines: Vec<LineRt>,
    pub last_route: Mutex<Option<superba_core::RouterLineRoute>>,
    /// Stored login of an official member (`None` for the others, and for an
    /// official member without one: it then serves only the mixed-login
    /// client's own token).
    pub vault: Option<Arc<crate::official::Vault>>,
}

impl std::fmt::Debug for MemberRt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemberRt")
            .field("id", &self.cfg.id)
            .field("lines", &self.lines.len())
            .finish_non_exhaustive()
    }
}

/// One configuration generation. In-flight requests keep the generation they
/// started with; a reload swaps in a new one.
pub(crate) struct Generation {
    pub number: u64,
    pub config: RouterConfig,
    pub router_token: Secret,
    pub members: Vec<MemberRt>,
    /// Upstream client for HTTP requests (HTTP/1.1 or h2).
    pub http: Upstream,
    /// Upstream client for WebSocket handshakes (HTTP/1.1 only).
    pub ws: Upstream,
    /// Client for unauthenticated health probes (with a total timeout).
    pub probe: Upstream,
    pub sticky: Mutex<StickyTable>,
    /// The Claude Code ingress of this configuration.
    pub claude: Option<crate::claude::rt::ClaudeRt>,
    /// The OpenAI ingress of this configuration.
    pub openai: crate::openai::rt::OpenAiRt,
    pub catalog: crate::catalog::Catalog,
    pub merged_catalog: crate::merged_catalog::Catalog,
}

impl Generation {
    /// The pin of a conversation at `now`. With
    /// [`crate::config::Tuning::return_to_preferred`] a pin on a fallback member
    /// is ignored once a line of an earlier member is available again, so the
    /// conversation goes back to the preferred member.
    pub fn pin(&self, key: &str, now: Instant) -> Option<crate::sticky::Pin> {
        let pin = lock(&self.sticky).get(key, now)?;
        if self.config.tuning.return_to_preferred
            && self
                .members
                .iter()
                .take(pin.member)
                .any(|m| m.lines.iter().any(|l| lock(&l.health).is_available(now)))
        {
            return None;
        }
        Some(pin)
    }
}

impl Generation {
    /// Build a generation; validates the configuration and the secrets.
    /// `budget` sizes the upstream connection pool.
    pub fn build(
        number: u64,
        config: RouterConfig,
        secrets: &RouterSecrets,
        budget: &Budget,
        paths: Option<&crate::paths::RouterPaths>,
    ) -> Result<Self> {
        config.validate()?;
        secrets.validate_for(&config)?;
        let t = &config.tuning;
        let policy = BreakerPolicy {
            threshold: t.breaker_threshold,
            base: Duration::from_millis(t.breaker_base_ms),
            max: Duration::from_millis(t.breaker_max_ms),
        };
        let mut members = Vec::with_capacity(config.members.len());
        for m in &config.members {
            if m.kind == crate::MemberKind::Official {
                let vault = secrets.official_tokens.get(&m.id).map(|t| {
                    Arc::new(crate::official::Vault::new(
                        &m.id,
                        Some(t.clone()),
                        config.official_token_url(),
                        paths.cloned().map(crate::official::persist_to),
                    ))
                });
                let mut auth = HeaderValue::from_static("Bearer -");
                auth.set_sensitive(true);
                members.push(MemberRt {
                    cfg: m.clone(),
                    last_route: Mutex::new(None),
                    auth,
                    vault,
                    lines: m
                        .lines
                        .iter()
                        .map(|l| LineRt {
                            cfg: l.clone(),
                            health: Mutex::new(LineHealth::new(policy)),
                            counters: LineCounters::default(),
                            probing: AtomicBool::new(false),
                        })
                        .collect(),
                });
                continue;
            }
            let key = secrets.key(&m.id).ok_or_else(|| Error::Secret {
                message: format!("no API key for router member {:?}", m.id),
            })?;
            let mut auth =
                HeaderValue::from_str(&format!("Bearer {}", key.expose())).map_err(|_| {
                    Error::Secret {
                        message: format!(
                            "the API key of router member {:?} contains invalid characters",
                            m.id
                        ),
                    }
                })?;
            auth.set_sensitive(true);
            members.push(MemberRt {
                cfg: m.clone(),
                last_route: Mutex::new(None),
                auth,
                vault: None,
                lines: m
                    .lines
                    .iter()
                    .map(|l| LineRt {
                        cfg: l.clone(),
                        health: Mutex::new(LineHealth::new(policy)),
                        counters: LineCounters::default(),
                        probing: AtomicBool::new(false),
                    })
                    .collect(),
            });
        }
        let claude = config
            .claude
            .as_ref()
            .map(|c| crate::claude::rt::ClaudeRt::build(c, &config, secrets))
            .transpose()?;
        let openai = crate::openai::rt::OpenAiRt::build(&config);
        let http = Upstream::build(&config, ClientKind::Http, budget)?;
        let ws = Upstream::build(&config, ClientKind::WebSocket, budget)?;
        let probe = Upstream::build(&config, ClientKind::Probe, budget)?;
        Ok(Self {
            number,
            sticky: Mutex::new(StickyTable::new(
                Duration::from_secs(t.sticky_ttl_secs),
                t.sticky_capacity,
            )),
            router_token: secrets.router_token.clone(),
            config,
            members,
            claude,
            openai,
            http,
            ws,
            probe,
            catalog: crate::catalog::Catalog::default(),
            merged_catalog: crate::merged_catalog::Catalog::default(),
        })
    }

    /// What compaction routing needs to know about the members.
    pub fn member_facts(&self) -> Vec<crate::compaction::MemberFacts<'_>> {
        self.members
            .iter()
            .map(|m| crate::compaction::MemberFacts {
                id: &m.cfg.id,
                name: &m.cfg.name,
                compaction: self.config.compaction_support(&m.cfg.id),
            })
            .collect()
    }

    /// Keep the stored logins of `old` across a reload: a vault that may
    /// have refreshed since the files were read is the source of truth unless
    /// the user stored a different login meanwhile.
    pub fn inherit_vaults(&mut self, old: &Generation) {
        for m in self.members.iter_mut() {
            let Some(prev) = old
                .members
                .iter()
                .find(|o| o.cfg.id == m.cfg.id)
                .and_then(|o| o.vault.clone())
            else {
                continue;
            };
            let replace = match &m.vault {
                None => false,
                Some(new) => match (new.try_current(), prev.try_current()) {
                    // A spent login is replaced by a new sign-in.
                    (Some(n), Some(p)) => n.account_id == p.account_id && !p.expired,
                    // Refreshing right now: the old vault holds the newest token.
                    _ => true,
                },
            };
            if replace {
                m.vault = Some(prev);
            }
        }
    }

    /// `member/line` label for logs and the route header.
    pub fn label(&self, member: usize, line: usize) -> String {
        let m = &self.members[member];
        format!("{}/{}", m.cfg.id, m.lines[line].cfg.id)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClientKind {
    Http,
    WebSocket,
    Probe,
}

/// An upstream client. Requests to plain-http upstreams (loopback, or a member
/// whose custom site has explicit HTTP consent) bypass the system proxy: an
/// HTTP proxy would see the member's key and the conversation in clear text.
/// Everything else (and every other use, through `Deref`) uses the configured
/// client.
pub(crate) struct Upstream {
    configured: reqwest::Client,
    /// Without any proxy; `None` when the configured client has none either.
    direct: Option<reqwest::Client>,
}

impl Upstream {
    fn build(config: &RouterConfig, kind: ClientKind, budget: &Budget) -> Result<Self> {
        let configured = build_client(config, kind, budget, config.use_system_proxy)?;
        let direct = config
            .use_system_proxy
            .then(|| build_client(config, kind, budget, false))
            .transpose()?;
        Ok(Self { configured, direct })
    }

    /// The client for `url`.
    pub(crate) fn for_url(&self, url: &url::Url) -> &reqwest::Client {
        match &self.direct {
            Some(direct) if url.scheme() == "http" => direct,
            _ => &self.configured,
        }
    }

    pub(crate) fn get(&self, url: url::Url) -> reqwest::RequestBuilder {
        self.for_url(&url).get(url)
    }

    pub(crate) fn post(&self, url: url::Url) -> reqwest::RequestBuilder {
        self.for_url(&url).post(url)
    }

    pub(crate) fn request(&self, method: http::Method, url: url::Url) -> reqwest::RequestBuilder {
        self.for_url(&url).request(method, url)
    }
}

impl std::ops::Deref for Upstream {
    type Target = reqwest::Client;
    fn deref(&self) -> &reqwest::Client {
        &self.configured
    }
}

fn build_client(
    config: &RouterConfig,
    kind: ClientKind,
    budget: &Budget,
    proxy: bool,
) -> Result<reqwest::Client> {
    let t = &config.tuning;
    // Idle upstream connections hold descriptors too: capped per host, closed
    // after a while (reqwest keeps any number for 90 s by default).
    let idle_per_host = budget.pool_max_idle_per_host;
    let mut b = reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(t.connect_timeout_ms))
        // A redirect is passed back to Codex, never followed with a member's key.
        .redirect(reqwest::redirect::Policy::none())
        // Bodies pass through byte for byte: never decode a response, even if
        // feature unification enables reqwest's decompression elsewhere.
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd()
        .tcp_keepalive(Duration::from_secs(30))
        .tcp_nodelay(true)
        .pool_idle_timeout(Duration::from_secs(t.pool_idle_timeout_secs));
    if !proxy {
        b = b.no_proxy();
    }
    if let Some(path) = &config.extra_ca_file {
        let pem = std::fs::read(path).map_err(|e| Error::io(path, &e))?;
        let certs = reqwest::Certificate::from_pem_bundle(&pem)
            .map_err(|e| Error::parse("router extra CA file", e))?;
        b = b.tls_certs_merge(certs);
    }
    match kind {
        ClientKind::Http => b = b.pool_max_idle_per_host(idle_per_host),
        // Upgrades need HTTP/1.1; ALPN must not pick h2. An upgraded connection
        // leaves the pool, and one that was refused is not worth keeping.
        ClientKind::WebSocket => b = b.http1_only().pool_max_idle_per_host(0),
        ClientKind::Probe => {
            b = b
                .timeout(Duration::from_millis(t.probe_timeout_ms))
                .pool_max_idle_per_host(0);
        }
    }
    b.build()
        .map_err(|e| Error::other(format!("router HTTP client: {}", e.without_url())))
}

/// Topology view used by candidate selection.
pub(crate) struct View<'a> {
    pub generation: &'a Generation,
    pub websocket_only: bool,
    /// Members a compaction-aware request may go to ([`crate::compaction`]).
    pub route: &'a crate::compaction::Route,
}

impl Topology for View<'_> {
    fn members(&self) -> usize {
        self.generation.members.len()
    }
    fn lines(&self, member: usize) -> usize {
        self.generation.members[member].lines.len()
    }
    fn eligible(&self, member: usize) -> bool {
        let m = &self.generation.members[member];
        (!self.websocket_only || m.cfg.websocket)
            && self.route.allows(member)
            && self.generation.config.serves_codex(&m.cfg.id)
            && self
                .generation
                .config
                .upstream_protocol(&m.cfg.id, crate::translate::ir::Protocol::Responses)
                .is_some()
    }
    fn available(&self, member: usize, line: usize, now: Instant) -> bool {
        lock(&self.generation.members[member].lines[line].health).is_available(now)
    }
    fn reopens_at(&self, member: usize, line: usize) -> Option<Instant> {
        lock(&self.generation.members[member].lines[line].health).open_until()
    }
    fn failover(&self) -> bool {
        self.generation.config.tuning.failover_enabled
    }
}

/// Totals since start.
#[derive(Debug, Default)]
pub(crate) struct Totals {
    pub requests: AtomicU64,
    pub active_requests: AtomicU64,
    pub websockets: AtomicU64,
    pub active_websockets: AtomicU64,
    pub failovers: AtomicU64,
    pub unavailable: AtomicU64,
    pub rejected: AtomicU64,
    pub ws_refused: AtomicU64,
    pub local_answers: AtomicU64,
    /// Upstream WebSocket connections with per-message deflate.
    pub deflate_websockets: AtomicU64,
    /// Request bytes for members before the router's compression (request
    /// bodies of every attempt, WebSocket request frames).
    pub upload_bytes: AtomicU64,
    /// The same bytes as sent (zstd / deflate where used); shared with the
    /// deflate layer of each socket, which counts its frames itself
    /// ([`crate::ws_deflate`]).
    pub upload_wire_bytes: Arc<AtomicU64>,
}

impl Totals {
    /// `raw` request bytes went to a member as `wire` bytes.
    pub fn note_upload(&self, raw: usize, wire: usize) {
        self.upload_bytes.fetch_add(raw as u64, Ordering::Relaxed);
        self.upload_wire_bytes
            .fetch_add(wire as u64, Ordering::Relaxed);
    }
}

/// State shared by every connection.
pub(crate) struct Shared {
    pub generation: RwLock<Arc<Generation>>,
    pub paths: Option<RouterPaths>,
    pub instance_id: String,
    pub admin_token: Secret,
    pub started: Instant,
    pub started_at_ms: u64,
    pub listen: SocketAddr,
    pub totals: Totals,
    pub events: Mutex<VecDeque<RouteEvent>>,
    pub shutdown: tokio::sync::watch::Sender<bool>,
    /// Request log, live rows, requests in flight, turn totals.
    pub stats: Arc<StatsHub>,
    /// zstd and WebSocket refusals met at run time (kept across reloads).
    pub transports: crate::transport::TransportMemory,
    /// Sessions whose next WebSocket handshake gets 426: a frame of theirs
    /// needed HTTP Responses ([`crate::ws_catalog`]).
    pub ws_http: crate::ws_catalog::HttpSessions,
    /// Admissions, connection places and local shortages.
    pub limits: Limits,
    /// When to try opening the request log again (it failed for want of
    /// descriptors).
    pub stats_retry: Mutex<Option<Instant>>,
    /// WSL listeners currently bound (user bug 45).
    pub wsl_bound: Mutex<Vec<SocketAddr>>,
    /// Claude Code ingress state kept across reloads (model lists,
    /// `count_tokens` support).
    pub claude: crate::claude::ClaudeState,
    /// OpenAI ingress state kept across reloads (model lists, fields members
    /// refused).
    pub openai: crate::openai::OpenAiState,
    /// Members whose native Gemini endpoint refused `:countTokens` (404 / 405 / 501),
    /// kept until the expiry instant so requests fall back to local estimation.
    pub gemini_no_count: Mutex<std::collections::HashMap<String, Instant>>,
    pub compaction_proxy: crate::compaction_proxy::Keys,
    /// ChatGPT backend calls answered locally, by route
    /// ([`crate::local_backend`]).
    pub local_routes: Mutex<std::collections::BTreeMap<&'static str, u64>>,
}

impl Shared {
    /// The current generation.
    pub fn current(&self) -> Arc<Generation> {
        self.generation
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Replace the generation (and apply its statistics settings).
    pub fn install(&self, generation: Generation) {
        self.apply_stats(generation.config.stats.as_ref());
        *self.generation.write().unwrap_or_else(|p| p.into_inner()) = Arc::new(generation);
    }

    /// Start (or adjust) the request log. A start that failed because this
    /// process is out of descriptors is a local shortage and is tried again a
    /// minute later ([`Shared::retry_stats`]).
    pub fn apply_stats(&self, cfg: Option<&crate::stats::StatsConfig>) {
        match self.stats.apply(cfg) {
            Ok(()) => *lock(&self.stats_retry) = None,
            Err(e) if crate::limits::is_file_limit_error(&e) => {
                self.local_file_limit(Place::RequestLog, &e.detail());
                *lock(&self.stats_retry) = Some(Instant::now() + crate::limits::WARN_EVERY);
            }
            Err(e) => {
                *lock(&self.stats_retry) = None;
                tracing::warn!(error = %e, "request log unavailable; not recording");
            }
        }
    }

    /// Open the request log again if it failed for want of descriptors and its
    /// retry is due.
    pub fn retry_stats(&self) {
        let due = lock(&self.stats_retry).is_some_and(|at| Instant::now() >= at);
        if due {
            self.apply_stats(self.current().config.stats.as_ref());
        }
    }

    /// Record a routing event (and log it).
    pub fn event(
        &self,
        kind: RouteEventKind,
        member: Option<&str>,
        line: Option<&str>,
        detail: Option<String>,
    ) {
        let ev = RouteEvent {
            at_ms: unix_ms(),
            kind,
            member: member.map(str::to_owned),
            line: line.map(str::to_owned),
            detail,
        };
        tracing::info!(
            kind = ?ev.kind,
            member = ev.member.as_deref().unwrap_or("-"),
            line = ev.line.as_deref().unwrap_or("-"),
            detail = ev.detail.as_deref().unwrap_or(""),
            "route event"
        );
        self.push_event(ev);
    }

    /// A local "too many open files" at `place`: counted, logged as a warning
    /// and shown as an event at most once a minute, never a line's failure.
    /// Returns the text for the 503 answer.
    pub fn local_file_limit(&self, place: Place, error: &dyn std::fmt::Display) -> String {
        let detail = error.to_string();
        let limit = self.limits.budget.open_files_limit;
        let text = match limit {
            Some(n) => format!(
                "too many open files on this computer (limit {n}) while {place}; no line was marked down"
            ),
            None => format!(
                "too many open files on this computer while {place}; no line was marked down"
            ),
        };
        if let Some(suppressed) = self.limits.note_file_limit(&place, &detail) {
            tracing::warn!(
                %place,
                error = %detail,
                open_files_limit = ?limit,
                in_flight = self.limits.in_flight(),
                connections = self.limits.open_connections(),
                not_logged_since = suppressed,
                "local open-file limit reached; answering 503 local_router_busy (not a line failure)"
            );
            self.push_event(RouteEvent {
                at_ms: unix_ms(),
                kind: RouteEventKind::LocalLimit,
                member: None,
                line: None,
                detail: Some(text.clone()),
            });
        }
        text
    }

    /// A request that got no admission in time. Returns the text for the 503
    /// answer.
    pub fn local_busy(&self) -> String {
        let max = self.limits.budget.max_concurrent;
        let text = format!(
            "local router busy: {max} requests and WebSocket sessions are already in progress; try again shortly"
        );
        if let Some(suppressed) = self.limits.note_busy() {
            tracing::warn!(
                max_concurrent = max,
                open_files_limit = ?self.limits.budget.open_files_limit,
                not_logged_since = suppressed,
                "every admission in use; answering 503 local_router_busy"
            );
            self.push_event(RouteEvent {
                at_ms: unix_ms(),
                kind: RouteEventKind::LocalLimit,
                member: None,
                line: None,
                detail: Some(text.clone()),
            });
        }
        text
    }

    fn push_event(&self, ev: RouteEvent) {
        let mut ring = lock(&self.events);
        if ring.len() >= EVENT_RING {
            ring.pop_front();
        }
        ring.push_back(ev);
    }

    /// Ask the server to stop.
    pub fn request_shutdown(&self) {
        let _ = self.shutdown.send(true);
    }
}

/// Decrements a gauge when dropped.
pub(crate) struct GaugeGuard {
    shared: Arc<Shared>,
    pick: fn(&Totals) -> &AtomicU64,
}

impl GaugeGuard {
    /// Increment the gauge now; decrement on drop.
    pub fn new(shared: Arc<Shared>, pick: fn(&Totals) -> &AtomicU64) -> Self {
        pick(&shared.totals).fetch_add(1, Ordering::Relaxed);
        Self { shared, pick }
    }
}

impl Drop for GaugeGuard {
    fn drop(&mut self) {
        (self.pick)(&self.shared.totals).fetch_sub(1, Ordering::Relaxed);
    }
}
