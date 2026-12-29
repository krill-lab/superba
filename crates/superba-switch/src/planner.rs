//! Planning (plan 5.2): gather facts through the component traits, resolve the
//! destination, and assemble a [`SwitchPlan`] whose local restart decision comes
//! from the pure table in [`crate::rules`]. Planning never writes.
//!
//! Probes that are not available yet (`Error::NotImplemented` from a component
//! still being written) degrade to a warning; only the configuration engine is
//! mandatory, because nothing can be written without it.

use std::collections::{BTreeMap, BTreeSet};

use superba_core::{
    AppSession, ApplyPlan, AuthMode, BaselineExtras, BlockReason, BuiltinProfile, CdpMode,
    CodexFileKind, CodexFiles, CodexHome, CodexPath, ConfigState, EnvOp, EnvPlan, EnvSnapshot,
    Error, FileChange, Line, LineCaps, LocalizedText, MigrationPlan, MigrationRequest,
    MigrationSelector, ModelCheck, Notice, PlanAlternative, PlanChoice, PlanDestination,
    ProcessInfo, Profile, ProfileId, ProfileSet, ProviderRestore, RemoteHost, RemotePlan,
    ResolvedEndpoints, ResolvedMode, ResolvedProfile, RestartKind, RestoreTarget, Result, Secret,
    SessionReport, Site, SiteId, SiteKind, StashScope, SwitchIntent, SwitchPlan, SwitchRequest,
    TargetId, ThreadActivity,
    catalog::{self, KRILL_SITE_ID, OFFICIAL_SITE_ID, PROFILE_OFFICIAL, PROFILE_ORIGINAL},
    codex::{ENV_AUTHAPI_BASE_URL, LEGACY_KRILL_PROVIDER, PROVIDER_OPENAI, VersionCapability},
};

use superba_config::settings::{HomeInput, PreviewTarget, plan_settings, preview_changes};
use superba_core::{ConsumerKind, PlanSettings, SettingsConsumer, SettingsPlan};

use crate::Switcher;
use crate::journal::SwitchJournal;
use crate::messages::text;
use crate::rules::{
    self, AppFacts, ConsumerRole, LocalFacts, VersionedConsumer, decide_local, decide_remote,
};

/// Age after which a stashed ChatGPT login probably needs a new sign-in (plan 9.4).
pub const LOGIN_STASH_WARN_DAYS: i64 = 14;

/// Label of the desktop app in version messages.
pub const APP_CONSUMER_LABEL: &str = "ChatGPT app";

/// What `execute` needs besides the serializable plan.
#[derive(Clone, Debug)]
pub(crate) struct PlanContext {
    pub home: CodexHome,
    pub site: Option<Site>,
    pub auth: Option<AuthMode>,
    pub key: Option<Secret>,
    pub endpoints: Option<ResolvedEndpoints>,
    pub session: Option<AppSession>,
    pub hosts: Vec<RemoteHost>,
    pub baseline_missing: bool,
    pub baseline_released: bool,
    pub baseline_extras: BaselineExtras,
    pub profile_update: Option<ProfileUpdate>,
    pub install_id: Option<String>,
    pub safe_mode: bool,
    /// Launch the app with its speed menu for API keys
    /// ([`superba_core::Settings::app_speed_menu`]).
    pub app_speed_menu: bool,
    /// Launch the app with forced composer predictions
    /// ([`superba_core::Settings::app_predictions`]).
    pub app_predictions: bool,
    /// The app's language a launch asks for
    /// ([`superba_core::Settings::app_language`], resolved by
    /// [`Switcher::app_launch_language`]).
    pub app_language: superba_core::LaunchLanguage,
    /// Launch the app with its browser and Computer Use flags filled in
    /// ([`superba_core::Settings::app_features`]).
    pub app_features: bool,
    pub restart_app: bool,
    pub rollback_migration: Option<String>,
    pub rollback_remote: Option<TargetId>,
    pub uninstall: Option<bool>,
    /// The settings part of the plan (settings plans per home, diff preview).
    pub settings: superba_core::PlanSettings,
    /// Router mode: new member order and configuration, applied before writing.
    pub router_update: Option<(Vec<ProfileId>, crate::router::BuiltMembers)>,
    /// Router mode: mixed login account to accept (`Some(None)`: none).
    pub official_client: Option<Option<String>>,
    /// Router intent: router mode to store after a successful switch.
    pub router_enabled_after: Option<bool>,
    /// Settings sync: the record stored for the host after it succeeded.
    pub host_sync: Option<(TargetId, superba_core::HostSync)>,
    /// App Codex pin: what to launch the app with and store afterwards.
    pub pin: Option<crate::versions::PinPlan>,
    /// Model catalog file written before `config.toml` names it.
    pub catalog: Option<crate::models::CatalogWrite>,
    /// Keep the switch journal's older entries (no pruning): the one-time
    /// re-apply of user bug 137 deletes nothing (remove after alpha.14+N).
    pub keep_history: bool,
    /// The local home's catalog record after a successful switch (`Some(None)`
    /// = no catalog any more; `None` = untouched).
    pub catalog_record: Option<Option<crate::models::CatalogRecord>>,
    /// A pin change's rewrite of the local `config.toml` for the new Codex (a
    /// rebuilt catalog file, or the key left out), decided at execution.
    pub pin_config: Option<ApplyPlan>,
    /// GH#5: `auth.json` is left to another tool (kept by a restore or a
    /// hand-off): its key is never sent anywhere to verify the result.
    pub kept_foreign_auth: bool,
    /// WSL distributions the plan leaves out because they are stopped (user
    /// bug 54): recorded as pending after a successful switch.
    pub wsl_pending: Vec<(TargetId, Option<Error>)>,
    /// User bug 58: the model kept in the local `config.toml`, recorded after
    /// the apply (`Some(None)` = none kept; `None` = the local home is not
    /// written).
    pub kept_model: Option<Option<String>>,
    /// User bug 63: the model kept in each WSL distribution the plan writes
    /// (target, its `CODEX_HOME`, the model or `None`), recorded after that
    /// distribution's apply.
    pub kept_host_models: Vec<KeptHostModel>,
}

/// The model a plan keeps in one WSL distribution (user bug 63).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptHostModel {
    /// The distribution.
    pub target_id: TargetId,
    /// Its `CODEX_HOME`.
    pub codex_home: String,
    /// The model written to keep what its Codex runs now (`None` = none).
    pub model: Option<String>,
}

impl PlanContext {
    /// A context that carries nothing but the home (remote-only and app plans).
    pub(crate) fn bare(home: CodexHome, safe_mode: bool) -> Self {
        Self {
            home,
            site: None,
            auth: None,
            key: None,
            endpoints: None,
            session: None,
            hosts: Vec::new(),
            baseline_missing: false,
            baseline_released: false,
            baseline_extras: BaselineExtras::default(),
            profile_update: None,
            install_id: None,
            safe_mode,
            app_speed_menu: false,
            app_predictions: false,
            app_language: superba_core::LaunchLanguage::Unchanged,
            app_features: false,
            restart_app: false,
            rollback_migration: None,
            rollback_remote: None,
            uninstall: None,
            settings: PlanSettings::default(),
            router_update: None,
            official_client: None,
            router_enabled_after: None,
            host_sync: None,
            pin: None,
            catalog: None,
            keep_history: false,
            catalog_record: None,
            pin_config: None,
            kept_foreign_auth: false,
            wsl_pending: Vec::new(),
            kept_model: None,
            kept_host_models: Vec::new(),
        }
    }
}

/// Overrides to store into the profile after a successful switch.
#[derive(Clone, Debug)]
pub(crate) struct ProfileUpdate {
    pub profile_id: ProfileId,
    pub line_id: Option<superba_core::LineId>,
    pub auth_mode: Option<AuthMode>,
}

/// Accumulates findings while planning.
#[derive(Debug, Default)]
struct Draft {
    blocks: Vec<BlockReason>,
    choices: Vec<PlanChoice>,
    warnings: Vec<Notice>,
    alternatives: Vec<PlanAlternative>,
    cleanup: Vec<LocalizedText>,
}

impl Draft {
    fn block(&mut self, reason: BlockReason) {
        if !self.blocks.contains(&reason) {
            self.blocks.push(reason);
        }
    }

    fn warn(&mut self, t: LocalizedText) {
        self.warnings.push(Notice::warning(t));
    }

    fn info(&mut self, t: LocalizedText) {
        self.warnings.push(Notice::info(t));
    }

    /// A probe failed: missing implementations are informational, other errors are
    /// warnings.
    fn skipped(&mut self, what: &str, e: &Error) {
        let t = text("switch.warn.check_skipped")
            .arg("what", what)
            .arg("detail", e.to_string());
        if e.is_not_implemented() {
            tracing::debug!(what, error = %e, "probe not available");
            self.info(t);
        } else {
            self.warn(t);
        }
    }
}

/// The resolved destination of a request.
#[derive(Debug, Default)]
struct Dest {
    resolved: Option<ResolvedProfile>,
    site: Option<Site>,
    line: Option<Line>,
    auth: Option<AuthMode>,
    key: Option<Secret>,
    endpoints: Option<ResolvedEndpoints>,
    caps: Option<LineCaps>,
    label: LocalizedText,
    profile_id: Option<ProfileId>,
    writes_local: bool,
    env_op: Option<EnvOp>,
    migration: Option<MigrationRequest>,
    restart_app: bool,
    rollback_migration: Option<String>,
    rollback_remote: Option<TargetId>,
    uninstall: Option<bool>,
    profile_update: Option<ProfileUpdate>,
    /// Restore of the original configuration: provider question pending.
    restore_provider_question: Option<String>,
    install_id: Option<String>,
    /// The profile's Codex settings (token destinations), filtered per home by the
    /// settings plan.
    codex_settings: Option<superba_core::CodexSettings>,
    /// Router mode: the direct resolution remote hosts get.
    remote_resolved: Option<ResolvedProfile>,
    /// Router mode: new member order and configuration to apply before writing.
    router_update: Option<(Vec<ProfileId>, crate::router::BuiltMembers)>,
    /// Router mode: the official account the router accepts from local Codex
    /// (mixed login), `Some(None)` = router tokens only.
    official_client: Option<Option<String>>,
    /// Router intent: router mode to store after a successful switch.
    router_enabled_after: Option<bool>,
    /// The local home goes through the router (which maps model names per
    /// member).
    routed: bool,
    /// Model catalog file to write before `config.toml`.
    catalog: Option<crate::models::CatalogWrite>,
    /// Catalog record after success (see [`PlanContext::catalog_record`]).
    catalog_record: Option<Option<crate::models::CatalogRecord>>,
    /// GH#5: a hand-off to another tool (no restart, nothing migrated).
    hand_off: bool,
    /// The local `model` is the one Codex runs with now, kept across an auth
    /// change (user bug 58).
    kept_model: bool,
    /// The app runs this computer's Codex inside this WSL distribution ("Run
    /// Codex in WSL", user bug 54 (b)).
    legacy_wsl: Option<String>,
    /// Another saved ChatGPT account replaces the live login (PR #20).
    account_change: bool,
}

/// One line judged for a switch (auth decision, Codex path, blocks).
struct LineEval {
    auth: AuthMode,
    path: CodexPath,
    blocks: Vec<BlockReason>,
}

/// Judge `line` for the profile's API key from its probe (`None` = not probed).
fn evaluate_line(site: &Site, line: &Line, caps: Option<&LineCaps>, wanted: AuthMode) -> LineEval {
    let decision = superba_core::key_auth_for(site, caps, wanted);
    let mut blocks = Vec::new();
    let mut path = site
        .capabilities
        .codex_paths
        .first()
        .copied()
        .unwrap_or(CodexPath::BackendApiCodex);
    if let Some(c) = caps {
        if !c.reachable || c.codex_path.is_none() {
            blocks.push(BlockReason::LineUnavailable {
                line_id: line.id.clone(),
            });
        } else {
            if let Some(access) = &c.key_access
                && !access.is_ok()
            {
                blocks.push(BlockReason::KeyRejected {
                    line_id: line.id.clone(),
                    access: access.clone(),
                });
            }
            if let Some(p) = c.codex_path {
                path = p;
            }
        }
    }
    let auth = decision.mode.unwrap_or(AuthMode::ApiKey);
    if auth == AuthMode::Pat {
        // A personal access token signs in through the line's ChatGPT-style
        // API (`/backend-api/`), over https only.
        path = CodexPath::BackendApiCodex;
        if !line.origin.is_https() && blocks.is_empty() {
            blocks.push(BlockReason::AuthModeUnavailable {
                line_id: line.id.clone(),
                auth_mode: AuthMode::Pat,
            });
        }
    }
    if decision.mode.is_none() && blocks.is_empty() {
        blocks.push(BlockReason::AuthModeUnavailable {
            line_id: line.id.clone(),
            auth_mode: wanted,
        });
    }
    LineEval { auth, path, blocks }
}

/// True when a key-based home changes between an API key and a personal
/// access token (the app signs in to, or out of, the token's account).
fn auth_mode_change(from: Option<AuthMode>, to: Option<AuthMode>) -> bool {
    match (from, to) {
        (Some(a), Some(b)) if a.uses_key() && b.uses_key() => {
            (a == AuthMode::Pat) != (b == AuthMode::Pat)
        }
        _ => false,
    }
}

/// `observed` (an environment value) names `origin`, ignoring a trailing `/`.
fn same_origin(observed: Option<&str>, origin: &str) -> bool {
    observed.is_some_and(|v| v.trim().trim_end_matches('/') == origin.trim_end_matches('/'))
}

/// Label of the local Codex home in the diff preview.
pub const LOCAL_TARGET_LABEL: &str = "This computer";

/// The desktop app's bundled Codex and the first CLI on the PATH.
pub(crate) fn local_consumers(
    install_id: Option<&str>,
    installs: &[superba_core::AppInstall],
    binaries: &[superba_core::CodexBinary],
) -> Vec<SettingsConsumer> {
    let mut consumers = Vec::new();
    if let Some(install) = install_id
        .and_then(|id| installs.iter().find(|i| i.id == id))
        .or_else(|| installs.first())
    {
        consumers.push(SettingsConsumer::new(
            ConsumerKind::DesktopApp,
            APP_CONSUMER_LABEL,
            install.bundled_codex_version.clone(),
        ));
    }
    // The app's own Codex copies are the app's, not a CLI (user bug 55).
    if let Some(cli) = superba_core::app::terminal_cli(binaries) {
        consumers.push(SettingsConsumer::new(
            ConsumerKind::CliProcesses,
            superba_core::paths::display_path(&cli.path),
            cli.version.clone(),
        ));
    }
    consumers
}

/// Paths the applied profile manages (Superba wrote them last time).
pub(crate) fn owned_setting_paths(state: &ConfigState, set: &ProfileSet) -> Vec<String> {
    state
        .active
        .as_ref()
        .and_then(|a| a.profile_id.as_ref())
        .and_then(|id| set.profile(id))
        .map(|p| {
            let video = VIDEO_SERVER.iter().filter(|_| p.video_tools);
            p.codex_settings
                .paths()
                .chain(video.copied())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// The relay's video tools in `config.toml`
/// ([`superba_core::settings::OwnSetting::VideoTools`]): address, tool timeout.
const VIDEO_SERVER: [&str; 2] = [
    "mcp_servers.krill_video.url",
    "mcp_servers.krill_video.tool_timeout_sec",
];

/// Seconds a video tool may take.
const VIDEO_TIMEOUT_SECS: i64 = 180;

/// Add the router's video MCP server to `wanted` when the destination's
/// profile asks for it. Only through the router, whose address carries no key;
/// with a personal access token Codex gets the tools as a hosted app.
fn add_video_server(set: &ProfileSet, dest: &Dest, wanted: &mut superba_core::CodexSettings) {
    let on = dest
        .profile_id
        .as_ref()
        .and_then(|id| set.profile(id))
        .is_some_and(|p| p.video_tools);
    let krill = dest
        .site
        .as_ref()
        .is_some_and(|s| s.kind == SiteKind::Krill);
    if !on || !krill || !dest.routed || dest.auth == Some(AuthMode::Pat) {
        return;
    }
    let (Some(endpoints), Some(token)) = (&dest.endpoints, &dest.key) else {
        return;
    };
    let url =
        superba_router::token::video_mcp_url(token.expose().as_bytes(), &endpoints.openai_base_url);
    let values = [
        superba_core::SettingValue::String(url.to_string()),
        superba_core::SettingValue::Integer(VIDEO_TIMEOUT_SECS),
    ];
    for (path, value) in VIDEO_SERVER.into_iter().zip(values) {
        if let Err(error) = wanted.set(path, value) {
            tracing::warn!(%error, path, "video tools not written");
        }
    }
}

/// First Codex is 0.131: earlier versions deserialize `config.toml`'s
/// `service_tier` as an enum of `fast` / `flex`.
const SERVICE_TIER_STRING_SINCE: superba_core::CodexVersion =
    superba_core::CodexVersion::new(0, 131, 0);

/// A local Codex (the app's, pin included, or the terminal's) older than
/// [`SERVICE_TIER_STRING_SINCE`], as (label, version).
fn old_service_tier_consumer(
    install_id: Option<&str>,
    installs: &[superba_core::AppInstall],
    binaries: &[superba_core::CodexBinary],
) -> Option<(String, superba_core::CodexVersion)> {
    let (app, cli) = crate::models::local_codexes(install_id, installs, binaries);
    [app, cli].into_iter().flatten().find_map(|c| {
        let v = c.version?;
        (v < SERVICE_TIER_STRING_SINCE).then(|| {
            let label = c
                .binary
                .map(|b| superba_core::paths::display_path(&b))
                .unwrap_or_else(|| "codex".to_owned());
            (label, v)
        })
    })
}

/// The model Codex runs with when the destination profile sets none: the value
/// in `config.toml`, unless the applied profile wrote that value itself (its own
/// model, a site's name for a mapped model or a tier-suffixed name). Then the
/// `model` key is Superba's and a switch that sets none restores the user's own
/// value from the baseline, so that value is the one a site's model map must see
/// (e2e s19: after a Krill profile with a default model, a custom site got the
/// user's model unmapped).
pub(crate) fn model_left_to_config(
    state: &ConfigState,
    set: &ProfileSet,
    sites: &[Site],
    baseline: Option<&superba_core::Baseline>,
) -> Option<String> {
    let current = state.model.clone();
    let applied = state
        .active
        .as_ref()
        .and_then(|a| a.profile_id.as_ref())
        .and_then(|id| set.profile(id));
    // The engine knows when Superba's last apply wrote the key (also a model
    // kept across an auth change, user bug 58, which no profile names).
    let wrote = state.model_owned
        || applied.is_some_and(|a| {
            let site = sites.iter().find(|s| s.id == a.site_id);
            a.model.model.is_some()
                || current.as_deref().is_some_and(|m| {
                    site.is_some_and(|s| {
                        s.model_map.values().any(|v| v == m)
                            || (s.capabilities.tier_model_suffix
                                && (m.ends_with("-fast") || m.ends_with("-ultrafast")))
                    })
                })
        });
    if !wrote {
        return current;
    }
    match baseline.and_then(|b| b.keys.iter().find(|k| k.path == "model")) {
        Some(snap) => snap.value.as_deref().and_then(toml_basic_string),
        None => current,
    }
}

/// The text of a TOML string value as the baseline records it (`"gpt-5"`,
/// `'gpt-5'`).
fn toml_basic_string(repr: &str) -> Option<String> {
    let r = repr.trim();
    if r.len() >= 2 && r.starts_with('\'') && r.ends_with('\'') {
        return Some(r[1..r.len() - 1].to_owned());
    }
    serde_json::from_str::<String>(r).ok()
}

/// Settings that are not written and engine notes, as plan notes.
fn report_settings(sp: &SettingsPlan, host: Option<&str>, draft: &mut Draft) {
    for skip in &sp.skipped {
        let t = text("switch.warn.setting_skipped")
            .arg("path", &skip.path)
            .arg_text("reason", skip.reason.text());
        draft.info(match host {
            Some(h) => text("switch.warn.on_host")
                .arg("host", h)
                .arg_text("text", t),
            None => t,
        });
    }
    for m in &sp.migrations {
        draft.info(text("switch.warn.setting_migration").arg_text("migration", m.text()));
    }
    for n in &sp.notes {
        if !draft.warnings.contains(n) {
            draft.warnings.push(n.clone());
        }
    }
}

/// The diff preview of a plan: every owned key that changes, local first.
fn preview(plan: &SwitchPlan, settings: &[SettingsPlan]) -> Vec<superba_core::SettingChange> {
    let restore = matches!(
        plan.config
            .as_ref()
            .and_then(|c| c.desired.as_ref())
            .map(|d| &d.mode),
        Some(ResolvedMode::Original { .. } | ResolvedMode::Generation { .. })
    );
    let local = TargetId::local();
    let mut out = Vec::new();
    if let Some(cp) = &plan.config {
        let sp = settings.iter().find(|p| p.home.as_ref() == Some(&local));
        out.extend(preview_changes(
            &cp.key_changes,
            sp,
            restore,
            PreviewTarget {
                id: &local,
                label: LOCAL_TARGET_LABEL,
            },
        ));
    }
    for rp in &plan.remotes {
        let sp = settings
            .iter()
            .find(|p| p.home.as_ref() == Some(&rp.target_id));
        let label = crate::messages::target_label(rp.target_id.as_str());
        out.extend(preview_changes(
            &rp.key_changes,
            sp,
            restore,
            PreviewTarget {
                id: &rp.target_id,
                label: &label,
            },
        ));
    }
    out
}

/// Environment variable naming a JSON file with extra sites (`[Site, ...]`) for
/// end-to-end tests: e.g. a Krill-kind site whose lines are loopback forwarders in
/// front of a test relay. Their lines are always marked [`LineSource::Test`]. Never
/// set in production.
pub const ENV_SUPERBA_TEST_SITES: &str = "SUPERBA_TEST_SITES";

/// Sites from [`ENV_SUPERBA_TEST_SITES`]; an unreadable file is logged and ignored.
pub(crate) fn test_sites(env: &dyn superba_core::EnvSource) -> Vec<Site> {
    let Some(path) = env.var_non_empty(ENV_SUPERBA_TEST_SITES) else {
        return Vec::new();
    };
    let parsed = std::fs::read(&path)
        .map_err(|e| e.to_string())
        .and_then(|b| serde_json::from_slice::<Vec<Site>>(&b).map_err(|e| e.to_string()));
    match parsed {
        Ok(mut sites) => {
            for s in &mut sites {
                for l in &mut s.lines {
                    l.source = superba_core::LineSource::Test;
                }
            }
            sites
        }
        Err(e) => {
            tracing::warn!(path, error = %e, "ignoring unreadable test sites");
            Vec::new()
        }
    }
}

/// Loopback e2e lines from `SUPERBA_TEST_LINES` (see
/// [`superba_net::ENV_SUPERBA_TEST_LINES`]), appended to the built-in Krill site.
/// An invalid value is logged and ignored.
fn add_test_lines(sites: &mut [Site], env: &dyn superba_core::EnvSource) {
    let Some(spec) = env.var_non_empty(superba_net::ENV_SUPERBA_TEST_LINES) else {
        return;
    };
    let lines = match superba_net::parse_test_lines(&spec) {
        Ok(lines) => lines,
        Err(e) => {
            tracing::warn!(error = %e, "ignoring invalid test lines");
            return;
        }
    };
    if let Some(krill) = sites.iter_mut().find(|s| s.id.as_str() == KRILL_SITE_ID) {
        for line in lines {
            if !krill.lines.iter().any(|l| l.id == line.id) {
                krill.lines.push(line);
            }
        }
    }
}

/// Built-in, test and custom sites (later ones never shadow earlier ids).
pub(crate) fn all_sites(set: &ProfileSet, env: &dyn superba_core::EnvSource) -> Vec<Site> {
    let mut sites = catalog::builtin_sites();
    add_test_lines(&mut sites, env);
    for s in test_sites(env).iter().chain(&set.custom_sites) {
        if !sites.iter().any(|b| b.id == s.id) {
            sites.push(s.clone());
        }
    }
    sites
}

/// Responses base URL of a compatible site's line: the line origin plus the base
/// path recorded in its models endpoint (`/v1/models` -> `<origin>/v1`), as
/// [`superba_net::new_compatible_site`] builds it.
pub(crate) fn compatible_base_url(
    site: &Site,
    line: Option<&superba_core::LineId>,
) -> Option<url::Url> {
    let line = match line {
        Some(id) => site.line(id)?,
        None => site.default_line()?,
    };
    let path = site
        .endpoints
        .models_unauth
        .strip_suffix("/models")
        .unwrap_or("")
        .trim_end_matches('/');
    if path.is_empty() {
        Some(line.origin.url().clone())
    } else {
        Some(line.origin.join(path))
    }
}

/// `Ok(None)` for `NotImplemented`, recording the skip; other errors as warnings.
fn soft<T>(draft: &mut Draft, what: &str, r: Result<T>) -> Option<T> {
    match r {
        Ok(v) => Some(v),
        Err(e) => {
            draft.skipped(what, &e);
            None
        }
    }
}

fn destination_label(site: &Site, line: Option<&Line>, auth: AuthMode) -> LocalizedText {
    match line {
        Some(l) => text("switch.destination.profile")
            .arg_text("site", site.name.clone())
            .arg_text("line", l.name.clone())
            .arg_text("mode", auth.text()),
        None => text("switch.destination.profile_no_line")
            .arg_text("site", site.name.clone())
            .arg_text("mode", auth.text()),
    }
}

/// The app's Codex core (its app-server processes) started after the current
/// generation was applied, so it already reads the configuration on disk.
fn app_core_current(processes: &[ProcessInfo], active: Option<&superba_core::ActiveState>) -> bool {
    let Some(active) = active else {
        return false;
    };
    let mut cores: Vec<ProcessInfo> = processes
        .iter()
        .filter(|p| p.kind == superba_core::CodexProcessKind::AppServer)
        .cloned()
        .collect();
    if cores.is_empty() || cores.iter().any(|p| p.started_at.is_none()) {
        return false;
    }
    rules::mark_stale(&mut cores, Some(active.applied_at));
    cores.iter().all(|p| !p.stale)
}

/// Why writes are refused for the account Superba runs as (sudo, another
/// Windows account; [`crate::privilege`]), or `None`.
pub(crate) fn account_block(env: &dyn superba_core::EnvSource) -> Option<BlockReason> {
    crate::privilege::current(env).block_reason()
}

#[cfg(unix)]
pub(crate) fn effective_root() -> bool {
    // SAFETY: geteuid has no preconditions and does not depend on environment variables.
    unsafe { libc::geteuid() == 0 }
}

#[cfg(not(unix))]
pub(crate) fn effective_root() -> bool {
    false
}

/// Never expose a privileged app over an unauthenticated loopback CDP port.
pub(crate) fn launch_cdp_mode(safe_mode: bool, is_root: bool) -> CdpMode {
    if safe_mode || is_root {
        CdpMode::Disabled
    } else {
        CdpMode::Auto
    }
}

impl Switcher {
    pub(crate) async fn site(&self, id: &SiteId) -> Result<Site> {
        let set = self.deps.profiles.load().await?;
        all_sites(&set, self.deps.ctx.env.as_ref())
            .into_iter()
            .find(|s| &s.id == id)
            .ok_or_else(|| Error::NotFound {
                what: format!("site {id}"),
            })
    }

    pub(crate) async fn plan_impl(&self, mut request: SwitchRequest) -> Result<SwitchPlan> {
        match &request.intent {
            SwitchIntent::HostSync { .. } => return self.plan_host_sync(request).await,
            SwitchIntent::AppCodexPin { .. } => return self.plan_pin(request).await,
            _ => {}
        }
        let d = &self.deps;
        let home = d.ctx.codex_home();
        let set = d.profiles.load().await?;
        let sites = all_sites(&set, self.deps.ctx.env.as_ref());
        let state = d.config.read_state(&home).await?;
        let baseline = d.config.baseline(&home).await?;
        let first_takeover = baseline.as_ref().is_none_or(|b| b.released);
        let mut draft = Draft::default();
        // "Take over everything" (GH#5) answers each change seen now.
        crate::ownership::expand_all_changed(&mut request, &state);
        let local = request.targets.local;
        // v0.3: a profile switch changes a remote host only when the host follows
        // this computer (its connection only); explicit targets stay as asked.
        // WSL distributions (user bug 45) follow by default, also for router on /
        // off, restores and uninstall; plan_remotes adds the ones without a
        // stored setting.
        let auto_targets = local && request.targets.remotes.is_empty();
        let wsl_follow = auto_targets && crate::wsl::participates(&request.intent);
        let profile_switch = matches!(request.intent, SwitchIntent::Profile { .. });
        let mut followed: Vec<TargetId> = if auto_targets {
            set.settings
                .hosts
                .iter()
                .filter(|(t, h)| {
                    let kind = superba_core::HostKind::of_target(t);
                    h.follows(kind)
                        && (profile_switch || (wsl_follow && kind == superba_core::HostKind::Wsl))
                })
                .map(|(t, _)| t.clone())
                .collect()
        } else {
            Vec::new()
        };
        if wsl_follow {
            // Which distributions run: a stopped one is never started by a
            // switch (user bug 54). `wsl.exe --list --running` starts none.
            if let Err(e) = d.remote.wsl_running().await
                && !e.is_not_implemented()
            {
                tracing::debug!(error = %e, "cannot tell which WSL distributions run");
            }
            // The distributions of this computer (Windows lists them) that
            // follow it, and for a restore the ones Superba wrote.
            let restore = crate::wsl::restores(&request.intent);
            if let Ok(hosts) = d.remote.discover(&home, &[], &[]).await {
                for h in hosts
                    .iter()
                    .filter(|h| h.kind == superba_core::HostKind::Wsl)
                {
                    if followed.contains(&h.target_id) {
                        continue;
                    }
                    let take = crate::wsl::follows(&set, h)
                        || (restore && d.remote.written(h).await.unwrap_or(false));
                    if take {
                        followed.push(h.target_id.clone());
                    }
                }
            }
        }
        request.targets.remotes.extend(followed.iter().cloned());

        if local {
            if state.journal_pending {
                draft.block(BlockReason::JournalPending);
            }
            if let Some(message) = &state.parse_error {
                draft.block(BlockReason::Unparseable {
                    path: home.config_toml(),
                    message: message.clone(),
                });
            }
        }
        if let Some(reason) = account_block(d.ctx.env.as_ref()) {
            draft.block(reason);
        }
        if local && effective_root() {
            draft.warn(text("switch.warn.root_no_hot_switch"));
        }
        if let Ok(unfinished) = SwitchJournal::new(&d.ctx.data_dir).unfinished()
            && !unfinished.is_empty()
        {
            draft.block(BlockReason::JournalPending);
        }

        let report = soft(&mut draft, "sessions", d.sessions.scan(&home).await);

        // --- app and CLI (before the destination: Automatic authentication
        //     needs the Codex versions that read this home) --------------------
        let installs =
            soft(&mut draft, "app installs", d.app.detect_installs().await).unwrap_or_default();
        // The app runs its pinned Codex when one is set: that version is the app
        // consumer for every version rule below.
        let installs = self.effective_installs(installs, &set).await;
        let binaries =
            soft(&mut draft, "codex binaries", d.app.codex_binaries().await).unwrap_or_default();
        let session = soft(&mut draft, "app session", d.app.running_session().await).flatten();
        // An app running on another Codex home does not read what we write: it is not
        // a consumer of this switch (and must never be restarted by it).
        let session = match session {
            Some(s) if s.codex_home.as_ref().is_some_and(|h| h != home.root()) => {
                draft.warn(
                    text("switch.doctor.codex_home_mismatch")
                        .arg(
                            "app_home",
                            s.codex_home
                                .as_ref()
                                .map(|h| superba_core::paths::display_path(h))
                                .unwrap_or_default(),
                        )
                        .arg("home", superba_core::paths::display_path(home.root())),
                );
                None
            }
            other => other,
        };
        let install_id = session
            .as_ref()
            .and_then(|s| s.install_id.clone())
            .or_else(|| set.settings.preferred_app_id.clone())
            .or_else(|| installs.first().map(|i| i.id.clone()));

        // --- destination ------------------------------------------------------
        let mut dest = self
            .resolve_destination(
                &request,
                &set,
                &sites,
                &state,
                baseline.as_ref(),
                &mut draft,
            )
            .await?;
        // An explicit install (RestartApp) wins over the running / preferred one.
        dest.install_id = dest.install_id.take().or(install_id);
        // The app's "Run Codex in WSL" (user bug 54 (b)): a Codex inside the
        // default distribution reads this home; router mode needs 127.0.0.1
        // to reach Windows from there.
        if local {
            let (notes, block, distro) = self.legacy_wsl_check(&home, dest.routed).await;
            dest.legacy_wsl = distro;
            draft.warnings.extend(notes);
            if let Some(b) = block {
                draft.block(b);
            }
        }

        // GH#5: restores, uninstall and hand-offs put back only what Superba
        // still owns; what another tool (or the user) changed since is kept and
        // named in the plan.
        if local && let Some(resolved) = dest.resolved.as_mut() {
            let kept_external = crate::ownership::keep_external(resolved, &state);
            if !kept_external.is_empty() {
                let source = self.change_attribution(&state).await.source;
                draft.warn(crate::ownership::kept_notice(&kept_external, &source));
            }
        }
        let kept_foreign_auth = dest.hand_off
            || dest.resolved.as_ref().is_some_and(|r| {
                r.key_resolutions.get(superba_core::AUTH_JSON_PATH)
                    == Some(&superba_core::KeyResolution::KeepCurrent)
            });

        // --- processes and the restart bridge --------------------------------------
        let processes: Vec<ProcessInfo> =
            soft(&mut draft, "processes", d.app.processes(&home).await).unwrap_or_default();
        let cdp_ok = session
            .as_ref()
            .and_then(|s| s.cdp.as_ref())
            .is_some_and(|c| c.owner_verified);
        let bridge_ready = match (&session, cdp_ok) {
            (Some(s), true) => soft(&mut draft, "restart bridge", d.app.probe_bridge(s).await)
                .is_some_and(|b| b.is_ready()),
            _ => false,
        };

        // --- version gates (plan 9.8) ------------------------------------------
        let site_kind = dest.site.as_ref().map(|s| s.kind);
        let caps = rules::required_capabilities(site_kind, dest.auth);
        if local && !caps.is_empty() {
            let consumers = rules::local_versioned_consumers(
                dest.install_id.as_deref(),
                &installs,
                &binaries,
                APP_CONSUMER_LABEL,
            );
            let gate = rules::gate_versions(&consumers, &caps);
            for b in gate.blocks {
                draft.block(b);
            }
            for b in gate.cli_too_old {
                if request.accept_unknown_versions {
                    if let BlockReason::VersionTooOld {
                        consumer,
                        found,
                        required,
                        ..
                    } = &b
                    {
                        draft.warn(
                            text("switch.warn.cli_too_old")
                                .arg("consumer", consumer)
                                .arg("found", found)
                                .arg("required", required),
                        );
                    }
                } else {
                    draft.block(b);
                }
            }
            self.unknown_versions(&gate.unknown, &request, &mut draft);
        }

        // --- Codex settings (decisions 3/4) ----------------------------------------
        let mut settings_plans: Vec<SettingsPlan> = Vec::new();
        if local
            && let Some(sp) = self
                .plan_local_settings(
                    &set, &state, &home, &installs, &binaries, &mut dest, &mut draft,
                )
                .await
        {
            settings_plans.push(sp);
        }

        // --- sessions (plan 10) --------------------------------------------------
        if local {
            self.legacy_sessions(&request, &state, report.as_ref(), &mut dest, &mut draft);
            if let Some(provider) = dest.restore_provider_question.clone() {
                let migrated_in: u32 = soft(
                    &mut draft,
                    "migration history",
                    d.sessions.history(&home).await,
                )
                .unwrap_or_default()
                .iter()
                .filter(|r| !r.rolled_back && r.to_provider == PROVIDER_OPENAI)
                .map(|r| r.by_source_provider.get(&provider).copied().unwrap_or(0))
                .sum();
                // Sessions under `openai` now, minus those there at takeover and
                // those Superba migrated in (they are counted separately).
                let created_during = report.as_ref().map_or(0, |r| {
                    let now = r.distribution().get(PROVIDER_OPENAI).copied().unwrap_or(0);
                    let before = baseline
                        .as_ref()
                        .and_then(|b| b.session_distribution.get(PROVIDER_OPENAI).copied())
                        .unwrap_or(0);
                    now.saturating_sub(before).saturating_sub(migrated_in)
                });
                draft.choices.push(PlanChoice::RestoreProvider {
                    baseline_provider: provider,
                    created_during,
                    migrated_in,
                });
            }
        }
        let migration = match (&dest.migration, local) {
            (Some(req), true) => self.plan_migration(&home, req, &mut draft).await,
            _ => None,
        };

        // --- model catalog (plan 4 #17) ---------------------------------------
        let model_check = if local && draft.blocks.is_empty() {
            let left = model_left_to_config(&state, &set, &sites, baseline.as_ref());
            let prefixes = router_prefixes(&set, &sites);
            self.check_model(&request, left, &prefixes, &mut dest, &mut draft)
                .await
        } else {
            None
        };

        // --- the model Codex runs with across an auth change (user bug 58) --------
        if local && draft.blocks.is_empty() && dest.writes_local {
            self.keep_model(
                &set,
                &sites,
                &state,
                baseline.as_ref(),
                &installs,
                &binaries,
                &mut dest,
                &mut draft,
            )
            .await;
        }

        // --- models: speed tier and model catalog file (v0.3) --------------------
        if local && draft.blocks.is_empty() {
            self.plan_models(&set, &state, &installs, &binaries, &mut dest, &mut draft)
                .await;
        }

        // --- local writes ---------------------------------------------------------
        let mut config_plan = None;
        let mut env_plan: Option<EnvPlan> = None;
        // Terminals open now cannot take a personal access token's auth address.
        let mut pat_terminals: Option<LocalizedText> = None;
        let mut certificate_env = None;
        let mut extras = BaselineExtras {
            session_distribution: report
                .as_ref()
                .map(SessionReport::distribution)
                .unwrap_or_default(),
            ..BaselineExtras::default()
        };
        if local && draft.blocks.is_empty() && dest.writes_local {
            if let Some(resolved) = &dest.resolved {
                match d.config.plan(&home, resolved).await {
                    Ok(p) => {
                        self.resolve_rendered_auth(&home, &state, &sites, &p, &mut dest)
                            .await?;
                        if let Some(EnvOp::Set {
                            take_over_foreign, ..
                        }) = &mut dest.env_op
                        {
                            *take_over_foreign = request.take_over_foreign_env.unwrap_or(false);
                        }
                        config_plan = Some(p);
                    }
                    Err(Error::Conflict { .. }) => {
                        let conflicts = state
                            .drift
                            .iter()
                            .filter(|k| !request.key_resolutions.contains_key(&k.path))
                            .cloned()
                            .collect::<Vec<_>>();
                        // The credential: unanswered, or answered "keep" for a
                        // switch (Superba cannot route Codex with another tool's
                        // key; only taking it over or cancelling is possible).
                        let auth = state.auth_drift.clone().filter(|a| {
                            request.key_resolutions.get(superba_core::AUTH_JSON_PATH)
                                != Some(&superba_core::KeyResolution::Overwrite)
                                // A login is stashed before a switch replaces it.
                                && !matches!(a.live, superba_core::AuthShape::ChatGpt { .. })
                        });
                        let source = self.change_attribution(&state).await.source;
                        draft.choices.push(PlanChoice::OwnedKeyConflict {
                            conflicts: if conflicts.is_empty() && auth.is_none() {
                                state.drift.clone()
                            } else {
                                conflicts
                            },
                            auth,
                            source,
                        });
                    }
                    Err(Error::Parse { what, message }) => draft.block(BlockReason::Unparseable {
                        path: home.root().join(what),
                        message,
                    }),
                    Err(e) => return Err(e),
                }
            }
            if let Some(op) = dest.env_op.clone() {
                env_plan = self
                    .plan_env(op, &request, first_takeover, &mut extras, &mut draft)
                    .await?;
                if let (Some(EnvOp::Set { value, .. }), Some(env), Some(AuthMode::Pat)) =
                    (&dest.env_op, &env_plan, dest.auth)
                {
                    pat_terminals = pat_terminal_note(env, value);
                }
            } else if first_takeover
                && let Some(r) = soft(
                    &mut draft,
                    "environment",
                    d.env.inspect(ENV_AUTHAPI_BASE_URL).await,
                )
            {
                extras.env = snapshots(&r);
                extras.legacy_env_lines = r.legacy_lines;
            }
            // With a personal access token the router serves Codex over TLS
            // too; any other destination needs no CA bundle of ours.
            let certificate_op = if dest.routed && dest.auth == Some(AuthMode::Pat) {
                let path =
                    superba_router::RouterPaths::new(&d.ctx.data_dir).client_certificate_pem();
                Some(EnvOp::Set {
                    value: path.to_string_lossy().into_owned(),
                    // The user's own CA roots are merged into the bundle before
                    // this edit, and Clear restores their lines.
                    take_over_foreign: true,
                })
            } else {
                let managed = d
                    .env
                    .inspect(superba_router::tls::CERT_ENV)
                    .await
                    .ok()
                    .is_some_and(|r| r.superba_value.is_some());
                managed.then_some(EnvOp::Clear)
            };
            if let Some(op) = certificate_op {
                match d.env.plan(superba_router::tls::CERT_ENV, op).await {
                    Ok(p) if !p.is_noop() => certificate_env = Some(p),
                    Ok(_) => {}
                    Err(e) if e.is_not_implemented() => {}
                    Err(e) => return Err(e),
                }
            }
        }

        // --- app facts and restart decision (plan 7.1) ------------------------
        let app_facts = match &session {
            Some(_) => AppFacts::Running {
                cdp: cdp_ok,
                bridge_ready,
            },
            None => AppFacts::NotRunning,
        };
        let primary =
            if local && session.is_some() && certificate_env.is_some() && draft.blocks.is_empty() {
                // A new app-server inherits the main process's old certificate
                // bundle. Entering/leaving TLS needs the main process restarted.
                RestartKind::FullAppRestart {
                    reason: superba_core::FullRestartReason::CertificateTrustChanged,
                }
            } else if !local {
                if draft.blocks.is_empty() {
                    RestartKind::None
                } else {
                    RestartKind::Blocked {
                        reasons: draft.blocks.clone(),
                    }
                }
            } else if dest.hand_off {
                // Nothing of the other tool's is touched and Codex picks up the
                // configuration at its next start (the other tool restarts it or
                // asks to).
                if draft.blocks.is_empty() {
                    RestartKind::None
                } else {
                    RestartKind::Blocked {
                        reasons: draft.blocks.clone(),
                    }
                }
            } else if dest.restart_app {
                if !draft.blocks.is_empty() {
                    RestartKind::Blocked {
                        reasons: draft.blocks.clone(),
                    }
                } else if session.is_some() {
                    RestartKind::FullAppRestart {
                        reason: if cdp_ok {
                            superba_core::FullRestartReason::Requested
                        } else {
                            superba_core::FullRestartReason::NoCdp
                        },
                    }
                } else {
                    RestartKind::None
                }
            } else {
                decide_local(&LocalFacts {
                    blocks: draft.blocks.clone(),
                    migration: migration.is_some() || dest.rollback_migration.is_some(),
                    current_family: state.auth.family(),
                    target_family: dest.auth.map(AuthMode::family),
                    account_change: dest.account_change,
                    auth_mode_change: auth_mode_change(state.auth.mode(), dest.auth),
                    auth_address_change: dest
                        .endpoints
                        .as_ref()
                        .and_then(|e| e.authapi_origin.as_ref())
                        .filter(|_| dest.auth == Some(AuthMode::Pat))
                        .is_some_and(|origin| {
                            session.as_ref().is_some_and(|s| {
                                !same_origin(s.authapi_env.value(), &origin.to_string())
                            })
                        }),
                    app: app_facts,
                    hot_supported: rules::platform_hot_supported(),
                })
            };

        // Router mode: a profile switch that only reorders the router's members
        // needs no restart (the router reloads; Codex keeps pointing at it).
        let primary = if local
            && !request.refresh_models
            && dest.router_update.is_some()
            && config_plan.as_ref().is_none_or(|c| c.writes_no_files())
            && env_plan.as_ref().is_none_or(|e| e.is_noop())
            && certificate_env.is_none()
            && migration.is_none()
            && !primary.is_blocked()
        {
            RestartKind::None
        } else {
            primary
        };

        // Nothing to do locally: no file or environment change, nothing to
        // migrate, and the app's Codex core already runs on this configuration
        // (it started after the current generation was written). A hot restart
        // would only interrupt running turns.
        let primary = if local
            && !request.refresh_models
            && primary.is_hot()
            && config_plan.as_ref().is_some_and(|c| c.writes_no_files())
            && env_plan.as_ref().is_none_or(|e| e.is_noop())
            && certificate_env.is_none()
            && migration.is_none()
            && app_core_current(&processes, state.active.as_ref())
        {
            RestartKind::None
        } else {
            primary
        };

        // --- turn activity (plan 7.4) -------------------------------------------
        let mut active_threads: Vec<ThreadActivity> = Vec::new();
        if local
            && let Some(a) = soft(
                &mut draft,
                "running conversations",
                d.app.turn_activity(&home, session.as_ref()).await,
            )
        {
            active_threads.extend(a.busy);
        }

        // --- remote hosts (plan 8) ---------------------------------------------
        let mut wsl_pending = Vec::new();
        let mut kept_host_models = Vec::new();
        let (hosts, remote_plans, remote_restarts) = self
            .plan_remotes(
                RemotesInput {
                    request: &request,
                    followed: &followed,
                    set: &set,
                    local: &state,
                    dest: &dest,
                    home: &home,
                    session: session.as_ref(),
                    processes: &processes,
                    caps: caps.as_slice(),
                },
                &mut active_threads,
                &mut wsl_pending,
                &mut kept_host_models,
                &mut draft,
            )
            .await;

        // --- consumers, warnings, alternatives ----------------------------------
        let restarts =
            rules::consumer_restarts(&primary, local, &processes, home.root(), &remote_restarts);
        if local && !primary.is_blocked() {
            // Windows, a ChatGPT Superba did not open: it cannot be asked to
            // quit, so the restart ends it by force; said before confirming
            // (user bug 76).
            if rules::quit_needs_force(self.tuning.windows_app, &primary, session.as_ref()) {
                draft.warn(text(superba_core::FORCE_QUIT_NOTICE));
            }
            if let Some(note) = pat_terminals.clone() {
                draft.warn(note);
            }
            self.consumer_warnings(&restarts, pat_terminals.is_some(), &mut draft);
            self.restart_notes(&primary, &mut draft);
            let dest_profile = dest.profile_id.as_ref().and_then(|id| set.profile(id));
            // Content another provider encrypted (GitHub issue 11): the local
            // rollouts only, nothing is sent; the router repairs requests
            // itself.
            if let Some(to) = dest.site.as_ref().filter(|_| !dest.routed) {
                let name =
                    dest_profile.map_or_else(|| to.name.fallback.clone(), |p| p.name.clone());
                let notes = self
                    .ciphertext_notes(
                        &set,
                        &sites,
                        state.active.as_ref().and_then(|a| a.site_id.as_ref()),
                        to,
                        &name,
                    )
                    .await;
                draft.warnings.extend(notes);
            }
            // Remote compaction (GitHub issue 3): cached checks and the local
            // rollouts only, nothing is sent.
            let notes = self
                .compaction_notes(
                    &set,
                    &sites,
                    crate::compaction::CompactionDest {
                        profile: dest_profile.filter(|_| !dest.routed),
                        site: dest.site.as_ref().filter(|_| !dest.routed),
                        key: dest.key.as_ref(),
                        from_site: state.active.as_ref().and_then(|a| a.site_id.as_ref()),
                        router_members: dest
                            .router_update
                            .as_ref()
                            .filter(|_| dest.routed)
                            .map(|(_, built)| built.config.members.as_slice()),
                    },
                )
                .await;
            draft.warnings.extend(notes);
            if dest.uninstall.is_some() {
                draft.cleanup.push(text("switch.destination.uninstall"));
            }
        }
        let remote_hosts: Vec<String> = remote_plans
            .iter()
            .filter(|p| p.blocked.is_empty())
            .map(|p| crate::messages::target_label(p.target_id.as_str()))
            .collect();
        if !remote_hosts.is_empty() {
            draft.warn(text("switch.warn.remotes").arg("hosts", remote_hosts.join(", ")));
        }

        let id = uuid::Uuid::new_v4().simple().to_string();
        let to = PlanDestination {
            profile_id: dest.profile_id.clone(),
            site_id: dest.site.as_ref().map(|s| s.id.clone()),
            line_id: dest.line.as_ref().map(|l| l.id.clone()),
            auth_mode: dest.auth,
            label: dest.label.clone(),
        };
        let plan = SwitchPlan {
            id: id.clone(),
            created_at: d.clock.now(),
            request,
            from: state.active.clone(),
            to,
            primary,
            restarts,
            config: config_plan,
            env: env_plan,
            certificate_env,
            migration,
            remotes: remote_plans,
            active_threads,
            model_check,
            choices: draft.choices,
            alternatives: draft.alternatives,
            warnings: draft.warnings,
            cleanup: draft.cleanup,
        };
        let mut changes = preview(&plan, &settings_plans);
        if dest.kept_model {
            crate::model_keep::mark_kept(&mut changes);
        }
        for k in kept_host_models.iter().filter(|k| k.model.is_some()) {
            crate::model_keep::mark_kept_on(&mut changes, &k.target_id);
        }
        let kept_model = plan.config.is_some().then(|| {
            dest.resolved
                .as_ref()
                .filter(|_| dest.kept_model)
                .and_then(|r| r.model.model.clone())
        });
        let settings = PlanSettings {
            changes,
            targets: settings_plans,
        };
        self.remember_plan(
            id,
            PlanContext {
                home,
                site: dest.site,
                auth: dest.auth,
                key: dest.key,
                endpoints: dest.endpoints,
                session,
                hosts,
                baseline_missing: first_takeover,
                baseline_released: baseline.as_ref().is_some_and(|b| b.released),
                baseline_extras: extras,
                profile_update: dest.profile_update,
                install_id: dest.install_id,
                safe_mode: set.settings.safe_mode,
                app_speed_menu: set.settings.app_speed_menu,
                app_predictions: set.settings.app_predictions,
                app_language: self.app_launch_language(&set.settings),
                app_features: set.settings.app_features,
                restart_app: dest.restart_app,
                rollback_migration: dest.rollback_migration,
                rollback_remote: dest.rollback_remote,
                uninstall: dest.uninstall,
                settings,
                router_update: dest.router_update,
                official_client: dest.official_client,
                router_enabled_after: dest.router_enabled_after,
                host_sync: None,
                pin: None,
                catalog: dest.catalog,
                keep_history: false,
                catalog_record: dest.catalog_record,
                pin_config: None,
                kept_foreign_auth,
                wsl_pending,
                kept_model,
                kept_host_models,
            },
        );
        Ok(plan)
    }

    /// Keep the model Codex runs with when the destination would let Codex
    /// choose another one ([`crate::model_keep`], user bug 58). Local only:
    /// remote hosts get the destination as it was.
    #[allow(clippy::too_many_arguments)]
    async fn keep_model(
        &self,
        set: &ProfileSet,
        sites: &[Site],
        state: &ConfigState,
        baseline: Option<&superba_core::Baseline>,
        installs: &[superba_core::AppInstall],
        binaries: &[superba_core::CodexBinary],
        dest: &mut Dest,
        draft: &mut Draft,
    ) {
        let (Some(site), Some(resolved), Some(auth)) =
            (dest.site.as_ref(), dest.resolved.as_ref(), dest.auth)
        else {
            return;
        };
        let left = model_left_to_config(state, set, sites, baseline);
        let (app, _) = crate::models::local_codexes(dest.install_id.as_deref(), installs, binaries);
        let version = app.and_then(|a| a.version);
        let direct = match (dest.routed, &dest.endpoints, &dest.key) {
            (false, Some(e), Some(k)) => Some((&e.openai_base_url, k)),
            _ => None,
        };
        let decision = self
            .plan_model_keep(crate::model_keep::KeepInput {
                state,
                set,
                site,
                dest_auth: auth,
                direct,
                resolved,
                left: left.as_deref(),
                client_version: version.as_ref(),
            })
            .await;
        match decision {
            crate::model_keep::KeepDecision::Nothing => {
                // "Run Codex in WSL" with a model the destination sets itself
                // (the profile's model, alpha.8 W90): nothing is kept, but the
                // app's Codex in that distribution moves to or from the router
                // with the same model; say so, as for a kept one (user bug 63).
                let routed_now = superba_core::router::codex_uses_router(
                    state,
                    set.settings.router.enabled,
                    self.deps
                        .router
                        .endpoint()
                        .ok()
                        .as_ref()
                        .map(|e| &e.base_url),
                );
                let model = resolved.model.model.clone();
                if let (Some(distro), Some(model)) = (&dest.legacy_wsl, model)
                    && routed_now != dest.routed
                    && state.model.as_deref() == Some(model.as_str())
                {
                    draft.info(
                        text("switch.models.keep_legacy_wsl")
                            .arg("distro", distro)
                            .arg("model", &model),
                    );
                }
            }
            crate::model_keep::KeepDecision::Note(n) => draft.warnings.push(n),
            crate::model_keep::KeepDecision::Keep { model, notice } => {
                if dest.remote_resolved.is_none() {
                    dest.remote_resolved = dest.resolved.clone();
                }
                draft.warnings.push(notice);
                // "Run Codex in WSL": the app's Codex inside that distribution
                // reads this config.toml (user bug 63).
                if let Some(distro) = &dest.legacy_wsl {
                    draft.info(
                        text("switch.models.keep_legacy_wsl")
                            .arg("distro", distro)
                            .arg("model", &model),
                    );
                }
                if let Some(r) = dest.resolved.as_mut() {
                    r.model.model = Some(model);
                }
                dest.kept_model = true;
            }
        }
    }

    /// Speed tier and model catalog of a key-based destination: `service_tier`
    /// is always written (`default` for Standard); a catalog file only when the
    /// profile needs one (built, preflighted, written at execution). A catalog
    /// that cannot be built or is refused by a local Codex blocks the switch.
    #[allow(clippy::too_many_arguments)]
    async fn plan_models(
        &self,
        set: &ProfileSet,
        state: &ConfigState,
        installs: &[superba_core::AppInstall],
        binaries: &[superba_core::CodexBinary],
        dest: &mut Dest,
        draft: &mut Draft,
    ) {
        let had_catalog = crate::models::current_record(
            &self.deps.ctx.data_dir,
            self.deps.ctx.codex_home().root(),
        )
        .is_some();
        let token = dest
            .resolved
            .as_ref()
            .is_some_and(|r| matches!(r.mode, ResolvedMode::Token { .. }));
        let profile = dest.profile_id.as_ref().and_then(|id| set.profile(id));
        let Some(profile) = profile.filter(|p| token && !p.is_builtin()) else {
            // Restores and the official login release the catalog key.
            if had_catalog && dest.resolved.is_some() {
                dest.catalog_record = Some(None);
            }
            return;
        };
        let Some(resolved) = dest.resolved.as_ref() else {
            return;
        };
        let Some(site) = dest.site.clone() else {
            return;
        };
        let auth = dest.auth.unwrap_or(AuthMode::ApiKey);
        // Without a default model the live one is suffixed; on a tier-suffix site
        // that may be the `<slug>-fast` name Superba wrote last time, whose base
        // gets the suffix again (never `<slug>-fast-fast`).
        // The `<slug>-<tier>` name Superba wrote last time, when the profile has
        // no default model: its base, written again when no tier name applies
        // now (the app's speed menu sends the tier as `service_tier`).
        let unsuffixed = resolved
            .model
            .model
            .is_none()
            .then_some(state.model.as_deref())
            .flatten()
            .filter(|_| site.capabilities.tier_model_suffix)
            .and_then(superba_models::split_tier_suffix)
            .map(|(base, _)| base.to_owned());
        let configured = resolved.model.model.clone().or_else(|| {
            state.model.clone().map(|m| {
                if site.capabilities.tier_model_suffix {
                    superba_models::split_tier_suffix(&m)
                        .map(|(base, _)| base.to_owned())
                        .unwrap_or(m)
                } else {
                    m
                }
            })
        });
        let cp = self
            .plan_catalog(crate::models::CatalogPlanInput {
                profile,
                site: &site,
                auth,
                routed: dest.routed,
                endpoints: dest.endpoints.as_ref(),
                key: dest.key.as_ref(),
                install_id: dest.install_id.as_deref(),
                installs,
                binaries,
                configured_model: configured,
            })
            .await;
        for n in cp.notes {
            if !draft.warnings.contains(&n) {
                draft.warnings.push(n);
            }
        }
        if let Some(reason) = cp.failed {
            draft.block(BlockReason::ModelCatalog { reason });
            return;
        }
        // Remote hosts get the destination without local-only model changes.
        if dest.remote_resolved.is_none() {
            dest.remote_resolved = dest.resolved.clone();
        }
        let speed = crate::models::profile_speed(profile);
        let tier = if cp.speed_via_model {
            superba_core::SpeedTier::Standard
        } else {
            speed
        };
        // Codex 0.110 - 0.130 parse `service_tier` as `fast` / `flex` only and
        // refuse the whole config.toml for any other value: with such a Codex on
        // this computer only `fast` is written.
        let too_old = old_service_tier_consumer(dest.install_id.as_deref(), installs, binaries);
        let Some(resolved) = dest.resolved.as_mut() else {
            return;
        };
        let has_limit_overrides = profile
            .model_overrides
            .values()
            .any(|o| o.context_window.is_some() || o.auto_compact.is_some());
        if dest.routed {
            // Router entries already contain the profile defaults and L4.
            // Global config keys would otherwise override every model entry.
            resolved.model.context_window = None;
            resolved.model.auto_compact = None;
            resolved.clear_global_model_limits = true;
        } else if profile.model.context_window.is_some() || profile.model.auto_compact.is_some() {
            // Clear stale unmanaged global counterparts (e.g. an old
            // `model_auto_compact_token_limit` when only context window is set).
            resolved.clear_global_model_limits = true;
        }
        resolved.model.speed = match too_old {
            Some((consumer, version)) if tier != superba_core::SpeedTier::Fast => {
                draft.warn(
                    text("switch.models.service_tier_old_codex")
                        .arg("consumer", consumer)
                        .arg("version", version)
                        .arg("tier", tier.config_value()),
                );
                None
            }
            _ => Some(tier),
        };
        if let Some(m) = cp.model {
            draft.info(text("switch.models.suffix_model").arg("model", &m));
            resolved.model.model = Some(m);
        } else if let Some(base) = unsuffixed {
            resolved.model.model = Some(base);
        }
        match cp.write {
            Some(w) => {
                resolved.model_catalog = Some(w.path.clone());
                if cp.folded_globals {
                    resolved.model.context_window = None;
                    resolved.model.auto_compact = None;
                    resolved.clear_global_model_limits = true;
                } else if has_limit_overrides {
                    resolved.clear_global_model_limits = true;
                }
                draft.info(
                    text("switch.models.catalog_written")
                        .arg("file", superba_core::paths::display_path(&w.path)),
                );
                if site.kind == SiteKind::Krill {
                    draft.warn(text("switch.models.fingerprint"));
                }
                dest.catalog = Some(w);
                dest.catalog_record = Some(cp.record);
            }
            None => {
                resolved.model_catalog = None;
                if had_catalog {
                    dest.catalog_record = Some(None);
                }
            }
        }
    }

    /// Filter the destination's Codex settings for the local home's Codex
    /// versions and store the result in the resolved profile.
    #[allow(clippy::too_many_arguments)]
    async fn plan_local_settings(
        &self,
        set: &ProfileSet,
        state: &ConfigState,
        home: &CodexHome,
        installs: &[superba_core::AppInstall],
        binaries: &[superba_core::CodexBinary],
        dest: &mut Dest,
        draft: &mut Draft,
    ) -> Option<SettingsPlan> {
        let mut wanted = dest.codex_settings.clone()?;
        add_video_server(set, dest, &mut wanted);
        let resolved = dest.resolved.as_mut()?;
        if !matches!(resolved.mode, ResolvedMode::Token { .. }) {
            return None;
        }
        let consumers = local_consumers(dest.install_id.as_deref(), installs, binaries);
        let bytes = tokio::fs::read(home.config_toml()).await.ok();
        let owned = owned_setting_paths(state, set);
        let local = TargetId::local();
        let input = HomeInput::new(&local, &consumers, self.deps.catalog.as_ref())
            .config_toml(bytes.as_deref())
            .owned_paths(&owned);
        let sp = plan_settings(&wanted, &input);
        resolved.settings = sp.apply.clone();
        report_settings(&sp, None, draft);
        Some(sp)
    }

    #[allow(clippy::too_many_arguments)]
    async fn resolve_destination(
        &self,
        request: &SwitchRequest,
        set: &ProfileSet,
        sites: &[Site],
        state: &ConfigState,
        baseline: Option<&superba_core::Baseline>,
        draft: &mut Draft,
    ) -> Result<Dest> {
        match &request.intent {
            SwitchIntent::Profile {
                profile_id,
                line_id,
                auth_mode,
            } => {
                let profile = set.profile(profile_id).ok_or_else(|| Error::NotFound {
                    what: format!("profile {profile_id}"),
                })?;
                match profile.builtin {
                    Some(BuiltinProfile::Original) => {
                        Ok(self.restore_original(request, None, baseline, false, draft))
                    }
                    Some(BuiltinProfile::Official) => Ok(self
                        .restore_official(request, Some(profile.id.clone()), draft)
                        .await),
                    None => {
                        let site = sites
                            .iter()
                            .find(|s| s.id == profile.site_id)
                            .cloned()
                            .ok_or_else(|| Error::NotFound {
                                what: format!("site {}", profile.site_id),
                            })?;
                        if site.kind == SiteKind::Official {
                            return Ok(self
                                .restore_official(request, Some(profile.id.clone()), draft)
                                .await);
                        }
                        self.token_destination(
                            request,
                            profile,
                            site,
                            line_id.clone(),
                            *auth_mode,
                            None,
                            draft,
                        )
                        .await
                    }
                }
            }
            SwitchIntent::Router { enable } => {
                let router = &set.settings.router;
                let applied = state.active.as_ref().and_then(|a| a.profile_id.as_ref());
                // Turning the router on applies a member whose key the router
                // can send as an API key (the applied one when it is such a
                // member): the rule of the Router page and `spb router enable`.
                // Turning it off, any key-based profile.
                let profile_id = if *enable {
                    Self::require_eligible_member(set, sites, applied)?
                } else {
                    let usable = |id: &ProfileId| {
                        set.profile(id).is_some_and(|p| {
                            let site = sites.iter().find(|s| s.id == p.site_id);
                            !p.is_builtin() && site.is_some_and(|s| s.kind != SiteKind::Official)
                        })
                    };
                    applied
                        .filter(|id| usable(id))
                        .or_else(|| router.members.iter().find(|id| usable(id)))
                        .cloned()
                        .ok_or_else(|| Error::NotFound {
                            what: "a key-based profile to switch".into(),
                        })?
                };
                let profile = set.profile(&profile_id).ok_or_else(|| Error::NotFound {
                    what: format!("profile {profile_id}"),
                })?;
                let site = sites
                    .iter()
                    .find(|s| s.id == profile.site_id)
                    .cloned()
                    .ok_or_else(|| Error::NotFound {
                        what: format!("site {}", profile.site_id),
                    })?;
                let mut dest = self
                    .token_destination(request, profile, site, None, None, Some(*enable), draft)
                    .await?;
                if !*enable && self.codex_routed(state) && dest.auth == Some(AuthMode::ApiKey) {
                    // API-key destinations need no auth address, but the router
                    // persisted one. Restore it through the ownership-aware
                    // persister before an uninstall can remove the router.
                    dest.env_op = Some(EnvOp::Clear);
                }
                // Only a switch of this computer turns the router on or off.
                dest.router_enabled_after = request.targets.local.then_some(*enable);
                // Router mode never changes the profile's stored line or auth.
                if let Some(u) = dest.profile_update.as_mut() {
                    u.line_id = None;
                    u.auth_mode = None;
                }
                Ok(dest)
            }
            SwitchIntent::Restore { target } => match target {
                RestoreTarget::Original { provider } => {
                    Ok(self.restore_original(request, Some(*provider), baseline, false, draft))
                }
                RestoreTarget::Official => Ok(self.restore_official(request, None, draft).await),
                RestoreTarget::Account { identity } => {
                    self.restore_account(request, identity, state, draft).await
                }
                RestoreTarget::Generation { generation } => {
                    let resolved = ResolvedProfile {
                        model_catalog: None,
                        clear_global_model_limits: false,
                        profile_id: None,
                        site_id: None,
                        line_id: None,
                        mode: ResolvedMode::Generation {
                            generation: *generation,
                        },
                        model: Default::default(),
                        key_resolutions: request.key_resolutions.clone(),
                        settings: Default::default(),
                    };
                    Ok(Dest {
                        resolved: Some(resolved),
                        label: text("switch.destination.generation").arg("generation", generation),
                        writes_local: true,
                        ..Dest::default()
                    })
                }
            },
            SwitchIntent::MigrateSessions { request: mreq } => {
                let mut mreq = mreq.clone();
                for id in &request.migration_exclude {
                    if !mreq.exclude.contains(id) {
                        mreq.exclude.push(id.clone());
                    }
                }
                Ok(Dest {
                    label: text("switch.destination.migrate"),
                    migration: Some(mreq),
                    ..Dest::default()
                })
            }
            SwitchIntent::RollbackMigration { migration_id } => Ok(Dest {
                label: text("switch.destination.rollback_migration").arg("id", migration_id),
                rollback_migration: Some(migration_id.clone()),
                ..Dest::default()
            }),
            SwitchIntent::Uninstall {
                delete_backups,
                provider,
            } => {
                let mut dest = if baseline.is_some() {
                    self.restore_original(request, *provider, baseline, true, draft)
                } else {
                    Dest {
                        env_op: Some(EnvOp::Clear),
                        writes_local: true,
                        ..Dest::default()
                    }
                };
                dest.label = text("switch.destination.uninstall");
                dest.uninstall = Some(*delete_backups);
                Ok(dest)
            }
            SwitchIntent::HandOff { to } => {
                // GH#5: restore only what Superba still owns (what the other tool
                // changed is kept by `ownership::keep_external`), provider
                // `openai` kept so no session gets hidden, nothing migrated.
                let mut dest = self.restore_original(
                    request,
                    Some(ProviderRestore::KeepOpenai),
                    baseline,
                    false,
                    draft,
                );
                if let Some(r) = dest.resolved.as_mut() {
                    r.mode = ResolvedMode::Release { to: to.clone() };
                }
                dest.migration = None;
                dest.restore_provider_question = None;
                dest.profile_id = None;
                dest.auth = None;
                dest.hand_off = true;
                draft.info(text("switch.ownership.hand_off_note"));
                dest.label = match to.tool() {
                    Some(_) => text("switch.destination.hand_off").arg_text("tool", to.text()),
                    None => text("switch.destination.hand_off_any"),
                };
                Ok(dest)
            }
            SwitchIntent::RestartApp { install_id } => Ok(Dest {
                label: text("switch.destination.restart_app"),
                restart_app: true,
                install_id: install_id.clone(),
                ..Dest::default()
            }),
            SwitchIntent::RollbackRemote { target_id } => {
                let journal = SwitchJournal::new(&self.deps.ctx.data_dir);
                if journal.last_remote(target_id)?.is_none() {
                    draft.block(BlockReason::UnsupportedTarget {
                        detail: format!("no recorded switch for {target_id}"),
                    });
                }
                Ok(Dest {
                    label: text("switch.destination.rollback_remote")
                        .arg("host", crate::messages::target_label(target_id.as_str())),
                    rollback_remote: Some(target_id.clone()),
                    ..Dest::default()
                })
            }
            other => Err(Error::Unsupported {
                what: format!("switch intent {other:?}"),
            }),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn token_destination(
        &self,
        request: &SwitchRequest,
        profile: &Profile,
        site: Site,
        line_override: Option<superba_core::LineId>,
        auth_override: Option<AuthMode>,
        router_override: Option<bool>,
        draft: &mut Draft,
    ) -> Result<Dest> {
        let d = &self.deps;
        // Key-based profiles use their key as an API key, or (Krill lines,
        // this computer only) as a personal access token when the profile or
        // the request asks for one.
        if let Some(mode) = auth_override
            && (!mode.uses_key() || !site.supports(mode))
        {
            draft.block(BlockReason::AuthModeUnavailable {
                line_id: line_override
                    .clone()
                    .or_else(|| profile.line_id.clone())
                    .unwrap_or_else(|| superba_core::LineId::new("-")),
                auth_mode: mode,
            });
        }
        let key = match &profile.key_ref {
            Some(r) => match d.secrets.get(r).await {
                Ok(k) if !k.is_empty() => Some(k),
                Ok(_) => {
                    draft.block(BlockReason::MissingKey);
                    None
                }
                Err(e) => {
                    draft.skipped("key", &e);
                    draft.block(BlockReason::MissingKey);
                    None
                }
            },
            None => {
                draft.block(BlockReason::MissingKey);
                None
            }
        };
        let router_settings = match d.profiles.load().await {
            Ok(set) => set.settings.router,
            Err(_) => Default::default(),
        };
        // A WSL distribution follows this computer's routing also when it is
        // switched alone ("Update now", `spb wsl update`: user bug 75), with
        // the router state of now (a pending router on / off is history); SSH
        // hosts stay direct.
        let router_override = router_override.filter(|_| request.targets.local);
        let routes_wsl = request
            .targets
            .remotes
            .iter()
            .any(|t| superba_core::HostKind::of_target(t) == superba_core::HostKind::Wsl);
        let mut router_on = router_override.unwrap_or(router_settings.enabled)
            && (request.targets.local || routes_wsl);
        // Ticket 16234: router mode is stored as on, but the router behind it
        // is gone (its service is not installed and nothing answers), so
        // nothing brings it back and a route through it would only be blocked.
        // A profile switch connects directly instead, says so, and stores
        // router mode as off once it succeeded (like `SwitchIntent::Router`).
        // An explicit router-on switch keeps the block; a router that is
        // installed but down keeps it too (its service manager restarts it).
        let router_gone = match router_override {
            None if router_on => self.router_gone().await,
            _ => None,
        };
        if let Some(detail) = &router_gone {
            router_on = false;
            draft.warn(
                text("switch.warn.router_gone")
                    .arg_text("site", site.name.clone())
                    .arg("detail", detail.clone()),
            );
        }

        let mut dest = Dest {
            site: Some(site.clone()),
            profile_id: Some(profile.id.clone()),
            writes_local: true,
            profile_update: Some(ProfileUpdate {
                profile_id: profile.id.clone(),
                line_id: line_override.clone(),
                auth_mode: auth_override,
            }),
            codex_settings: Some(profile.codex_settings.clone()),
            // Only a switch of this computer turns router mode off.
            router_enabled_after: (router_gone.is_some() && request.targets.local).then_some(false),
            ..Dest::default()
        };

        // Direct mode for the local home, and for remote hosts in router mode.
        let need_direct = !router_on || !request.targets.remotes.is_empty();
        let mut router_pat = false;
        let wanted = match auth_override.unwrap_or(profile.auth_mode) {
            AuthMode::Pat if !router_on && request.targets.local => AuthMode::Pat,
            AuthMode::Pat => {
                // Through the router: Codex on this computer signs in to the
                // router. In WSL ("Run Codex in WSL") it could not trust the
                // router's certificate.
                router_pat = router_on
                    && request.targets.local
                    && self.legacy_wsl(&d.ctx.codex_home()).await.is_none();
                if !router_pat {
                    draft.info(text("switch.warn.pat_api_key_elsewhere"));
                }
                AuthMode::ApiKey
            }
            _ => AuthMode::ApiKey,
        };
        let mut auth = AuthMode::ApiKey;
        let mut endpoints = None;
        if need_direct {
            // A compatible site created from a base URL keeps its base path in the
            // models endpoint (`<base>/models`); profiles without an explicit base
            // URL use it, so `openai_base_url` is not just the bare origin.
            let derived_base =
                if site.kind == SiteKind::Compatible && profile.base_url_override.is_none() {
                    compatible_base_url(&site, line_override.as_ref().or(profile.line_id.as_ref()))
                } else {
                    None
                };
            if let Some(base) = profile.base_url_override.as_ref().or(derived_base.as_ref()) {
                if superba_core::key_auth_for(&site, None, wanted)
                    .mode
                    .is_none()
                    || wanted == AuthMode::Pat
                {
                    draft.block(BlockReason::AuthModeUnavailable {
                        line_id: superba_core::LineId::new("-"),
                        auth_mode: wanted,
                    });
                }
                endpoints = Some(ResolvedEndpoints::for_site_base_url(&site, base)?);
            } else {
                let candidates = match &line_override {
                    Some(l) => vec![l.clone()],
                    None => {
                        let mut v = profile.line_priority();
                        v.retain(|l| site.line(l).is_some() && !profile.is_line_disabled(l));
                        if v.is_empty() {
                            // The site's default, or else its first enabled
                            // line; a disabled line is never switched to.
                            v.extend(
                                site.default_line()
                                    .map(|l| l.id.clone())
                                    .filter(|l| !profile.is_line_disabled(l))
                                    .or_else(|| profile.enabled_line_ids(&site).into_iter().next()),
                            );
                        }
                        v
                    }
                };
                if let Some(l) = &line_override
                    && profile.is_line_disabled(l)
                {
                    return Err(Error::invalid(format!(
                        "line {l} of provider {} is disabled; enable it before switching to it",
                        profile.id
                    )));
                }
                if candidates.is_empty() {
                    let missing = line_override.clone().or_else(|| profile.line_id.clone());
                    return Err(Error::NotFound {
                        what: match missing {
                            Some(l) => format!("line {l} of site {}", site.id),
                            None => format!("line for site {}", site.id),
                        },
                    });
                }
                if let Some(l) = &line_override
                    && site.line(l).is_none()
                {
                    return Err(Error::NotFound {
                        what: format!("line {l} of site {}", site.id),
                    });
                }
                let mut skipped_lines: Vec<(Line, LocalizedText)> = Vec::new();
                let mut chosen: Option<(Line, Option<LineCaps>, LineEval)> = None;
                let last = candidates.len() - 1;
                for (i, line_id) in candidates.iter().enumerate() {
                    let Some(line) = site.line(line_id).cloned() else {
                        continue;
                    };
                    let caps = self
                        .probe_for_switch(&site, &line, key.as_ref(), draft)
                        .await;
                    let eval = evaluate_line(&site, &line, caps.as_ref(), wanted);
                    if eval.blocks.is_empty() || i == last {
                        chosen = Some((line, caps, eval));
                        break;
                    }
                    let why = eval.blocks[0].text();
                    skipped_lines.push((line, why));
                }
                let (line, caps, eval) = chosen.ok_or_else(|| Error::NotFound {
                    what: format!("line for site {}", site.id),
                })?;
                if let Some((first, why)) = skipped_lines.first()
                    && eval.blocks.is_empty()
                {
                    draft.warn(
                        text("switch.warn.line_fallback")
                            .arg_text("first", first.name.clone())
                            .arg_text("reason", why.clone())
                            .arg_text("line", line.name.clone()),
                    );
                }
                let line_ok = eval.blocks.is_empty();
                for b in eval.blocks {
                    draft.block(b);
                }
                auth = eval.auth;
                if auth == AuthMode::Pat
                    && line_ok
                    && site.capabilities.key_check
                    && let Some(k) = key.as_ref()
                {
                    // The app signs in with the token through whoami: a line
                    // that does not answer it would leave ChatGPT signed out.
                    match d.prober.check_key(&site, &line, AuthMode::Pat, k).await {
                        Ok(check) if !check.access.is_ok() => {
                            draft.block(BlockReason::KeyRejected {
                                line_id: line.id.clone(),
                                access: check.access,
                            });
                        }
                        Ok(_) => {}
                        Err(e) => draft.skipped("personal access token", &e),
                    }
                }
                let resolved_endpoints = if auth == AuthMode::Pat {
                    ResolvedEndpoints::for_pat_line(&line.origin)
                } else {
                    ResolvedEndpoints::for_line(&line.origin, eval.path)
                };
                endpoints = match resolved_endpoints {
                    Ok(e) => Some(e),
                    Err(_) => {
                        draft.block(BlockReason::AuthModeUnavailable {
                            line_id: line.id.clone(),
                            auth_mode: eval.auth,
                        });
                        None
                    }
                };
                dest.caps = caps;
                dest.line = Some(line);
            }
        }

        let resolved = |endpoints: &ResolvedEndpoints, auth: AuthMode, key: &Secret| {
            let mut model = profile.model.clone();
            if let Some(m) = &request.model_override {
                model.model = Some(m.clone());
            }
            ResolvedProfile {
                model_catalog: None,
                clear_global_model_limits: false,
                profile_id: Some(profile.id.clone()),
                site_id: Some(site.id.clone()),
                line_id: None,
                mode: ResolvedMode::Token {
                    site_kind: site.kind,
                    auth,
                    endpoints: endpoints.clone(),
                    key: key.clone(),
                },
                model,
                key_resolutions: request.key_resolutions.clone(),
                settings: Default::default(),
            }
        };

        if router_on {
            // Remote hosts stay direct: keep the direct resolution for them
            // (an API key; `wanted` is never a personal access token here).
            if let (Some(e), Some(k)) = (&endpoints, &key) {
                let mut r = resolved(e, auth, k);
                r.line_id = dest.line.as_ref().map(|l| l.id.clone());
                dest.remote_resolved = Some(r);
            }
            self.route_through_router(
                profile,
                &site,
                router_pat,
                &router_settings,
                &mut dest,
                draft,
            )
            .await;
            if !request.targets.local {
                // Only the distributions are written: the router's members stay.
                dest.router_update = None;
            }
            if let (Some(e), Some(token)) = (dest.endpoints.clone(), dest.key.clone()) {
                let auth = dest.auth.unwrap_or(AuthMode::ApiKey);
                let mut r = resolved(&e, auth, &token);
                if auth == AuthMode::MixedOfficial {
                    // Krill's recommendations do not apply to the official
                    // login.
                    r.settings = Default::default();
                }
                dest.resolved = Some(r);
            }
            dest.label = text("switch.destination.router").arg_text("site", site.name.clone());
            return Ok(dest);
        }

        dest.auth = Some(auth);
        dest.label = destination_label(&site, dest.line.as_ref(), auth);
        if let (Some(endpoints), Some(key)) = (&endpoints, &key) {
            let mut r = resolved(endpoints, auth, key);
            r.line_id = dest.line.as_ref().map(|l| l.id.clone());
            dest.resolved = Some(r);
            if let Some(origin) = endpoints.authapi_origin.as_ref() {
                // A personal access token: terminal Codex needs the line's
                // auth address too (the app gets it at its launch).
                dest.env_op = Some(EnvOp::Set {
                    value: origin.to_string(),
                    take_over_foreign: false,
                });
            } else if self.authapi_persisted().await {
                // An API key needs no auth address: the one Superba
                // persisted for a personal access token goes.
                dest.env_op = Some(EnvOp::Clear);
            }
        }
        dest.endpoints = endpoints;
        dest.key = key;
        Ok(dest)
    }

    /// Probe a line with the profile's key (when the site can be probed).
    async fn probe_for_switch(
        &self,
        site: &Site,
        line: &Line,
        key: Option<&Secret>,
        draft: &mut Draft,
    ) -> Option<LineCaps> {
        let k = key?;
        if !(site.capabilities.latency_probe || site.capabilities.key_check) {
            return None;
        }
        match self.deps.prober.probe_with_key(site, line, k).await {
            Ok(c) => Some(c),
            Err(e) => {
                draft.skipped("line", &e);
                if e.is_not_implemented() {
                    None
                } else {
                    // Reported as an unreachable line.
                    Some(LineCaps {
                        site_id: site.id.clone(),
                        line_id: line.id.clone(),
                        checked_at: self.deps.clock.now(),
                        reachable: false,
                        latency_ms: None,
                        apikey_ok: false,
                        codex_path: None,
                        blocked_by_edge: false,
                        key_access: None,
                        checks: Vec::new(),
                        detail: Some(LocalizedText::new("", e.to_string())),
                    })
                }
            }
        }
    }

    /// Point the local destination at the router: its endpoint and local token
    /// (an API key, or with `pat` a personal access token), and the router's
    /// member order with `profile` first.
    async fn route_through_router(
        &self,
        profile: &Profile,
        site: &Site,
        pat: bool,
        router: &superba_core::RouterSettings,
        dest: &mut Dest,
        draft: &mut Draft,
    ) {
        let d = &self.deps;
        if superba_core::key_auth(site, None).mode.is_none() {
            draft.block(BlockReason::AuthModeUnavailable {
                line_id: superba_core::LineId::new("router"),
                auth_mode: AuthMode::ApiKey,
            });
        }
        dest.auth = Some(AuthMode::ApiKey);
        dest.line = None;
        dest.caps = None;
        dest.env_op = None;
        dest.routed = true;
        let endpoint = match d.router.endpoint() {
            Ok(e) => e,
            Err(e) => {
                draft.block(BlockReason::RouterUnavailable {
                    detail: e.to_string(),
                });
                return;
            }
        };
        if let superba_router::watchdog::Liveness::Down { detail } = d.router.liveness().await {
            draft.block(BlockReason::RouterUnavailable { detail });
            return;
        }
        let mut members = vec![profile.id.clone()];
        members.extend(router.members.iter().filter(|m| *m != &profile.id).cloned());
        let line = dest
            .profile_update
            .as_ref()
            .and_then(|u| u.line_id.as_ref());
        if members != router.members || line.is_some() {
            match d.profiles.load().await {
                Ok(mut set) => {
                    if let Some(line) = line
                        && let Some(p) = set.profiles.iter_mut().find(|p| p.id == profile.id)
                        && let Err(e) = p.prefer_line(site, line.clone())
                    {
                        draft.block(BlockReason::RouterUnavailable {
                            detail: e.to_string(),
                        });
                        return;
                    }
                    match self.build_router_members(&set, &members).await {
                        Ok(built) => dest.router_update = Some((members, built)),
                        Err(e) => draft.block(BlockReason::RouterUnavailable {
                            detail: e.to_string(),
                        }),
                    }
                }
                Err(e) => draft.block(BlockReason::RouterUnavailable {
                    detail: e.to_string(),
                }),
            }
        }
        let official = if router.mixed_login {
            let login = self.official_login().await;
            if login.is_none() {
                draft.warn(text("switch.warn.mixed_login_no_login"));
            }
            login
        } else {
            None
        };
        dest.official_client = Some(official.as_ref().map(|(account, _)| account.clone()));
        match &official {
            Some((_, email)) => draft.warn(
                text("switch.warn.mixed_login")
                    .arg("email", email.clone().unwrap_or_default())
                    .arg_text("site", site.name.clone())
                    .arg("port", endpoint.port),
            ),
            None => draft.warn(
                text("switch.warn.router_mode")
                    .arg_text("site", site.name.clone())
                    .arg("port", endpoint.port),
            ),
        }
        let pat = pat && official.is_none();
        let endpoints = if pat {
            let chatgpt = superba_router::token::backend_url(
                endpoint.token.expose().as_bytes(),
                &endpoint.base_url,
            );
            ResolvedEndpoints::for_pat_router(&endpoint.base_url, &chatgpt)
        } else {
            ResolvedEndpoints::for_base_url(&endpoint.base_url)
        };
        match endpoints {
            Ok(e) => {
                // Mixed login: auth.json keeps the official login and
                // chatgpt_base_url stays chatgpt.com; only model traffic is
                // routed. Otherwise Codex sends the router's local key as an
                // API key over HTTP loopback. Neither needs an auth address.
                // With a personal access token Codex asks the router who it
                // is, and gets the hosted apps (Sound) from it.
                if let (true, Some(origin)) = (pat, &e.authapi_origin) {
                    dest.auth = Some(AuthMode::Pat);
                    dest.env_op = Some(EnvOp::Set {
                        value: origin.to_string(),
                        take_over_foreign: false,
                    });
                } else if official.is_some() {
                    dest.auth = Some(AuthMode::MixedOfficial);
                    dest.env_op = Some(EnvOp::Clear);
                } else if self.authapi_persisted().await {
                    dest.env_op = Some(EnvOp::Clear);
                }
                dest.endpoints = Some(e);
                dest.key = Some(endpoint.token);
            }
            Err(e) => draft.block(BlockReason::RouterUnavailable {
                detail: e.to_string(),
            }),
        }
    }

    /// The official ChatGPT login of the local home for mixed login: the live
    /// one if `auth.json` holds it, else the stashed one (account id, email).
    async fn official_login(&self) -> Option<(String, Option<String>)> {
        let d = &self.deps;
        let home = d.ctx.codex_home();
        if let Ok(state) = d.config.read_state(&home).await
            && let superba_core::AuthShape::ChatGpt {
                account_id: Some(account),
                email,
            } = state.auth
            && !account.is_empty()
        {
            return Some((account, email));
        }
        let scope = StashScope::Local(home.root().to_path_buf());
        match d.config.login_stash(&scope).await {
            Ok(Some(info)) => info
                .account_id
                .filter(|a| !a.is_empty())
                .map(|a| (a, info.email)),
            _ => None,
        }
    }

    async fn restore_official(
        &self,
        request: &SwitchRequest,
        profile_id: Option<ProfileId>,
        draft: &mut Draft,
    ) -> Dest {
        let d = &self.deps;
        let home = d.ctx.codex_home();
        let scope = StashScope::Local(home.root().to_path_buf());
        match d.config.login_stash(&scope).await {
            Ok(None) => draft.warn(text("switch.warn.no_login_stash")),
            Ok(Some(info)) => {
                let since = info.last_refresh.unwrap_or(info.stashed_at);
                let days = d
                    .clock
                    .now()
                    .duration_since(since)
                    .map_or(0, |dur| (dur.as_secs() / 86_400) as i64);
                if days > LOGIN_STASH_WARN_DAYS {
                    draft.warn(text("switch.warn.login_stash_age").arg("days", days));
                }
            }
            Err(e) => draft.skipped("login", &e),
        }
        Self::official_dest(request, profile_id)
    }

    /// The official login with one saved account (PR #20): the same
    /// destination as [`Self::restore_official`], `auth.json` gets exactly
    /// that login. This computer only: remote hosts and WSL distributions
    /// never follow it (their logins are their own).
    async fn restore_account(
        &self,
        request: &SwitchRequest,
        identity: &str,
        state: &ConfigState,
        draft: &mut Draft,
    ) -> Result<Dest> {
        if !request.targets.local || !request.targets.remotes.is_empty() {
            return Err(Error::invalid(
                "a saved ChatGPT account can only be used on this computer",
            ));
        }
        let d = &self.deps;
        let scope = StashScope::Local(d.ctx.codex_home().root().to_path_buf());
        let account = d
            .config
            .login_accounts(&scope)
            .await?
            .into_iter()
            .find(|a| a.id == identity)
            .ok_or_else(|| Error::NotFound {
                what: "saved ChatGPT account".into(),
            })?;
        if !account.active
            && let Some(since) = account.last_refresh
        {
            let days = d
                .clock
                .now()
                .duration_since(since)
                .map_or(0, |dur| (dur.as_secs() / 86_400) as i64);
            if days > LOGIN_STASH_WARN_DAYS {
                draft.warn(text("switch.warn.login_stash_age").arg("days", days));
            }
        }
        let mut dest = Self::official_dest(request, None);
        if let Some(r) = dest.resolved.as_mut() {
            r.mode = ResolvedMode::ChatGptAccount {
                identity: account.id.clone(),
            };
        }
        dest.label = text("switch.destination.chatgpt_account").arg("email", &account.email);
        dest.account_change =
            !account.active && matches!(state.auth, superba_core::AuthShape::ChatGpt { .. });
        Ok(dest)
    }

    /// The official login's destination (no checks).
    fn official_dest(request: &SwitchRequest, profile_id: Option<ProfileId>) -> Dest {
        let site = catalog::official_site();
        Dest {
            resolved: Some(ResolvedProfile {
                model_catalog: None,
                clear_global_model_limits: false,
                profile_id: profile_id
                    .clone()
                    .or_else(|| Some(ProfileId::new(PROFILE_OFFICIAL))),
                site_id: Some(SiteId::new(OFFICIAL_SITE_ID)),
                line_id: None,
                mode: ResolvedMode::Official,
                model: Default::default(),
                key_resolutions: request.key_resolutions.clone(),
                settings: Default::default(),
            }),
            site: Some(site),
            auth: Some(AuthMode::OfficialChatGpt),
            label: text("switch.destination.official"),
            profile_id: profile_id.or_else(|| Some(ProfileId::new(PROFILE_OFFICIAL))),
            writes_local: true,
            ..Dest::default()
        }
    }

    fn restore_original(
        &self,
        request: &SwitchRequest,
        provider: Option<ProviderRestore>,
        baseline: Option<&superba_core::Baseline>,
        uninstall: bool,
        draft: &mut Draft,
    ) -> Dest {
        let Some(baseline) = baseline else {
            draft.block(BlockReason::NoBaseline);
            return Dest {
                label: text("switch.destination.original"),
                profile_id: Some(ProfileId::new(PROFILE_ORIGINAL)),
                ..Dest::default()
            };
        };
        let baseline_provider = baseline
            .provider_key
            .clone()
            .filter(|p| p != PROVIDER_OPENAI);
        let mut question = None;
        let provider = match (provider, &baseline_provider) {
            (Some(p), _) => p,
            (None, None) => ProviderRestore::Baseline {
                reverse_migrate: true,
            },
            (None, Some(bp)) => {
                question = Some(bp.clone());
                // Restoring means returning every managed key to its original
                // value, including absence. KeepOpenai rewrites the original
                // provider's base URL into a new top-level key, so it must be
                // an explicit answer to the session-visibility question.
                ProviderRestore::Baseline {
                    reverse_migrate: true,
                }
            }
        };
        let migration = match (provider, &baseline_provider) {
            (
                ProviderRestore::Baseline {
                    reverse_migrate: true,
                },
                Some(bp),
            ) => Some(MigrationRequest {
                to_provider: bp.clone(),
                // Resolved into ledger and generation ranges by `plan_migration`.
                selectors: Vec::new(),
                include_archived: true,
                exclude: request.migration_exclude.clone(),
            }),
            _ => None,
        };
        let _ = uninstall;
        Dest {
            resolved: Some(ResolvedProfile {
                model_catalog: None,
                clear_global_model_limits: false,
                profile_id: Some(ProfileId::new(PROFILE_ORIGINAL)),
                site_id: None,
                line_id: None,
                mode: ResolvedMode::Original { provider },
                model: Default::default(),
                key_resolutions: request.key_resolutions.clone(),
                settings: Default::default(),
            }),
            auth: baseline.auth.mode(),
            label: text("switch.destination.original"),
            profile_id: Some(ProfileId::new(PROFILE_ORIGINAL)),
            writes_local: true,
            env_op: Some(EnvOp::RestoreBaseline {
                snapshots: baseline.env.clone(),
                legacy_lines: baseline.legacy_env_lines.clone(),
            }),
            migration,
            restore_provider_question: question,
            ..Dest::default()
        }
    }

    fn unknown_versions(&self, unknown: &[String], request: &SwitchRequest, draft: &mut Draft) {
        for consumer in unknown {
            if request.accept_unknown_versions {
                draft.info(text("switch.warn.unknown_version_accepted").arg("consumer", consumer));
            } else {
                draft.choices.push(PlanChoice::UnknownVersion {
                    consumer: consumer.clone(),
                });
            }
        }
    }

    /// Plan 10.3: switching away from a legacy provider hides its sessions unless
    /// they are migrated; the user must choose.
    fn legacy_sessions(
        &self,
        request: &SwitchRequest,
        state: &ConfigState,
        report: Option<&SessionReport>,
        dest: &mut Dest,
        draft: &mut Draft,
    ) {
        let leaves_provider = matches!(
            dest.resolved.as_ref().map(|r| &r.mode),
            Some(
                ResolvedMode::Token { .. }
                    | ResolvedMode::Official
                    | ResolvedMode::ChatGptAccount { .. }
            )
        ) || matches!(
            dest.resolved.as_ref().map(|r| &r.mode),
            Some(ResolvedMode::Original {
                provider: ProviderRestore::KeepOpenai
            })
        );
        let Some(current) = state
            .model_provider
            .clone()
            .filter(|p| p != PROVIDER_OPENAI)
        else {
            return;
        };
        if !leaves_provider || dest.migration.is_some() {
            return;
        }
        let count = report
            .and_then(|r| r.by_provider.get(&current))
            .map_or(0, |p| p.distinct.max(p.threads));
        if count == 0 {
            return;
        }
        match request.legacy_sessions {
            None => draft.choices.push(PlanChoice::LegacySessions {
                providers: BTreeMap::from([(current, count)]),
            }),
            Some(superba_core::LegacySessionChoice::Migrate) => {
                dest.migration = Some(MigrationRequest {
                    to_provider: PROVIDER_OPENAI.to_owned(),
                    selectors: vec![MigrationSelector::Provider { provider: current }],
                    include_archived: true,
                    exclude: request.migration_exclude.clone(),
                });
            }
            Some(superba_core::LegacySessionChoice::Skip) => draft.warn(
                text("switch.warn.legacy_skipped")
                    .arg("count", count)
                    .arg("provider", current),
            ),
        }
    }

    async fn plan_migration(
        &self,
        home: &CodexHome,
        req: &MigrationRequest,
        draft: &mut Draft,
    ) -> Option<MigrationPlan> {
        let d = &self.deps;
        let mut req = req.clone();
        if req.selectors.is_empty() {
            // Reverse migration (plan 10.4 option 2): ledger of the takeover
            // migrations, plus sessions created while using a token provider.
            let history = soft(draft, "migration history", d.sessions.history(home).await)
                .unwrap_or_default();
            for r in history.iter().filter(|r| {
                !r.rolled_back
                    && r.to_provider == PROVIDER_OPENAI
                    && r.by_source_provider.contains_key(&req.to_provider)
            }) {
                req.selectors.push(MigrationSelector::Ledger {
                    migration_id: r.id.clone(),
                });
            }
            let generations =
                soft(draft, "generations", d.config.generations(home).await).unwrap_or_default();
            for (i, g) in generations.iter().enumerate() {
                if matches!(g.site_kind, Some(SiteKind::Krill | SiteKind::Compatible)) {
                    req.selectors.push(MigrationSelector::CreatedBetween {
                        provider: PROVIDER_OPENAI.to_owned(),
                        from: g.applied_at,
                        to: generations.get(i + 1).map(|n| n.applied_at),
                    });
                }
            }
            if req.selectors.is_empty() {
                return None;
            }
        }
        match d.sessions.plan(home, &req).await {
            Ok(p) if p.thread_count == 0 && p.rollout_count == 0 => None,
            Ok(p) => {
                let from: Vec<&str> = p.by_source_provider.keys().map(String::as_str).collect();
                draft.warn(
                    text("switch.warn.migration")
                        // One item per session; `thread_count` counts rows in every
                        // thread table (threads + catalogs), not sessions.
                        .arg(
                            "count",
                            if p.items.is_empty() {
                                p.thread_count.max(p.rollout_count)
                            } else {
                                u32::try_from(p.items.len()).unwrap_or(u32::MAX)
                            },
                        )
                        .arg(
                            "from",
                            if from.is_empty() {
                                LEGACY_KRILL_PROVIDER.to_owned()
                            } else {
                                from.join(", ")
                            },
                        )
                        .arg("to", &p.request.to_provider),
                );
                Some(p)
            }
            Err(e) => {
                draft.skipped("sessions", &e);
                draft.block(BlockReason::UnsupportedTarget {
                    detail: format!("session migration: {e}"),
                });
                None
            }
        }
    }

    /// `left_to_config`: the model Codex runs with when the destination
    /// profile sets none ([`model_left_to_config`]); `prefixes`: the router's
    /// provider segments ([`router_prefixes`]).
    async fn check_model(
        &self,
        request: &SwitchRequest,
        left_to_config: Option<String>,
        prefixes: &BTreeSet<String>,
        dest: &mut Dest,
        draft: &mut Draft,
    ) -> Option<ModelCheck> {
        if dest.routed {
            // The router maps Codex's model name per member and serves the
            // members' own catalogs: `config.toml` keeps the Codex name, so a
            // failover never sends one member's name to another.
            return None;
        }
        let site = dest.site.as_ref()?;
        let (endpoints, key) = (dest.endpoints.as_ref()?, dest.key.as_ref()?);
        let resolved = dest.resolved.as_mut()?;
        let from_config = resolved.model.model.is_none();
        let configured = resolved.model.model.clone().or(left_to_config)?;
        // Direct mode cannot rewrite requests: a model the site serves under
        // another name is written under that name.
        let current = site.site_model(&configured).to_owned();
        if from_config && current == configured && site.model_map.values().any(|m| m == &current) {
            // config.toml already holds the site's name (written by an earlier
            // switch to this site): keep writing it. Left unset, the owned
            // `model` key would go back to the user's own value, the name the
            // site does not serve.
            resolved.model.model = Some(current.clone());
        } else if current != configured {
            resolved.model.model = Some(current.clone());
            draft.info(
                text("switch.warn.model_mapped")
                    .arg_text("site", site.name.clone())
                    .arg("model", &configured)
                    .arg("mapped", &current),
            );
        }
        // Without the line's list to check against (GH#16): a name the router
        // gave the model (`krill/gpt-6.1-sol`, left in `config.toml` after the
        // router was turned off) goes back to the model's own name, which is
        // what the line serves; other names are left as they are.
        let unprefix = |resolved: &mut ResolvedProfile, draft: &mut Draft| {
            if request.model_override.is_some() {
                return;
            }
            let Some(bare) = strip_router_prefix(&current, prefixes) else {
                return;
            };
            let bare = site.site_model(bare).to_owned();
            resolved.model.model = Some(bare.clone());
            draft.warn(
                text("switch.warn.model_unprefixed")
                    .arg_text("site", site.name.clone())
                    .arg("model", &current)
                    .arg("replacement", &bare),
            );
        };
        if !site.capabilities.model_catalog {
            unprefix(resolved, draft);
            return None;
        }
        let models = match self
            .deps
            .prober
            .list_models_for_site(site, &endpoints.openai_base_url, key)
            .await
        {
            Ok(m) if !m.is_empty() => m,
            Ok(_) => {
                unprefix(resolved, draft);
                return None;
            }
            Err(e) => {
                draft.skipped("models", &e);
                unprefix(resolved, draft);
                return None;
            }
        };
        if models.iter().any(|m| m.id == current) {
            return Some(ModelCheck {
                current: Some(current),
                available: true,
                suggestions: Vec::new(),
            });
        }
        let suggestions = suggest_models(&current, models.iter().map(|m| m.id.as_str()));
        match (request.model_override.as_ref(), suggestions.first()) {
            (None, Some(replacement)) => {
                resolved.model.model = Some(replacement.clone());
                // Another model runs after the switch: a warning, never folded
                // away with the information (user bug 103).
                draft.warn(
                    text("switch.warn.model_missing")
                        .arg_text("site", site.name.clone())
                        .arg("model", &current)
                        .arg("replacement", replacement),
                );
            }
            _ => draft.choices.push(PlanChoice::ReplacementModel {
                current: current.clone(),
                suggestions: suggestions.clone(),
            }),
        }
        Some(ModelCheck {
            current: Some(current),
            available: false,
            suggestions,
        })
    }

    /// Restores are resolved by the config engine. Use their rendered auth and
    /// endpoints before deciding how to restart, including the saved key for PAT
    /// health checks. Never infer a key's site from the running app's environment.
    async fn resolve_rendered_auth(
        &self,
        home: &CodexHome,
        state: &ConfigState,
        sites: &[Site],
        plan: &ApplyPlan,
        dest: &mut Dest,
    ) -> Result<()> {
        if !matches!(
            dest.resolved.as_ref().map(|r| &r.mode),
            Some(ResolvedMode::Generation { .. } | ResolvedMode::Original { .. })
        ) {
            return Ok(());
        }
        let change = |kind| {
            plan.files
                .iter()
                .find(|f| f.kind == kind)
                .map(|f| &f.change)
        };
        let auth_change = change(CodexFileKind::AuthJson);
        let rendered_auth = match auth_change {
            Some(FileChange::Write { contents, .. }) => {
                superba_config::authjson::shape(Some(contents.expose())).mode()
            }
            Some(FileChange::Remove) => None,
            _ => state.auth.mode(),
        };
        dest.auth = plan
            .auth_mode
            .or_else(|| plan.auth_change.as_ref().and_then(|c| c.after.mode()))
            .or(rendered_auth)
            .or(dest.auth);
        let Some(auth) = dest.auth.filter(|a| a.uses_key()) else {
            return Ok(());
        };
        dest.key = match auth_change {
            Some(FileChange::Write { contents, .. }) => {
                superba_config::authjson::token_credentials(contents.expose()).map(|(_, key)| key)
            }
            Some(FileChange::Remove) => None,
            _ => self
                .deps
                .config
                .active_credentials(home)
                .await?
                .map(|c| c.key),
        };
        let rendered_state = match change(CodexFileKind::ConfigToml) {
            Some(FileChange::Write { contents, .. }) => self.deps.config.inspect_files(
                home.root(),
                &CodexFiles {
                    config_toml: Some(contents.clone()),
                    auth_json: None,
                },
            )?,
            Some(FileChange::Remove) => self
                .deps
                .config
                .inspect_files(home.root(), &CodexFiles::default())?,
            _ => state.clone(),
        };
        let Some(base) = rendered_state
            .openai_base_url
            .as_deref()
            .and_then(|s| url::Url::parse(s).ok())
        else {
            return Ok(());
        };
        let owner = plain_http_owner(sites, &base);
        let endpoints = match owner {
            Some(site) if auth == AuthMode::ApiKey => {
                ResolvedEndpoints::for_site_base_url(site, &base)?
            }
            _ => ResolvedEndpoints::for_base_url(&base)?,
        };
        if self.matches_router_endpoint(base.as_str()) {
            dest.routed = true;
            // A generation from router mode with a personal access token.
            if auth == AuthMode::Pat
                && let Some(chatgpt) = rendered_state
                    .chatgpt_base_url
                    .as_deref()
                    .and_then(|s| url::Url::parse(s).ok())
                && let Ok(e) = ResolvedEndpoints::for_pat_router(&base, &chatgpt)
            {
                if let Some(origin) = &e.authapi_origin {
                    dest.env_op = Some(EnvOp::Set {
                        value: origin.to_string(),
                        take_over_foreign: false,
                    });
                }
                dest.endpoints = Some(e);
                return Ok(());
            }
        }
        // Only a configured site that owns the restored API origin may receive
        // this key.
        if let Some((site, line)) = sites.iter().find_map(|site| {
            site.supports(auth)
                .then(|| site.line_for_origin(&endpoints.origin))
                .flatten()
                .map(|line| (site, line))
        }) {
            dest.site = Some(site.clone());
            dest.line = Some(line.clone());
        }
        dest.endpoints = Some(endpoints);
        Ok(())
    }

    /// Superba persisted `CODEX_AUTHAPI_BASE_URL` (for a personal access
    /// token or the router before user bug 139): the next switch clears it.
    async fn authapi_persisted(&self) -> bool {
        self.deps
            .env
            .inspect(ENV_AUTHAPI_BASE_URL)
            .await
            .is_ok_and(|r| r.superba_value.is_some())
    }

    async fn plan_env(
        &self,
        op: EnvOp,
        request: &SwitchRequest,
        capture_baseline: bool,
        extras: &mut BaselineExtras,
        draft: &mut Draft,
    ) -> Result<Option<EnvPlan>> {
        let d = &self.deps;
        let report = soft(
            draft,
            "environment",
            d.env.inspect(ENV_AUTHAPI_BASE_URL).await,
        );
        if let Some(r) = &report {
            if capture_baseline {
                extras.env = snapshots(r);
                extras.legacy_env_lines = r.legacy_lines.clone();
            }
            if matches!(op, EnvOp::Set { .. })
                && !r.foreign_lines.is_empty()
                && request.take_over_foreign_env.is_none()
            {
                draft.choices.push(PlanChoice::ForeignEnv {
                    lines: r.foreign_lines.clone(),
                });
            }
        }
        match d.env.plan(ENV_AUTHAPI_BASE_URL, op).await {
            Ok(p) if p.is_noop() => Ok(None),
            Ok(p) => Ok(Some(p)),
            Err(e) if e.is_not_implemented() => {
                draft.skipped("environment", &e);
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    async fn plan_remotes(
        &self,
        i: RemotesInput<'_>,
        active_threads: &mut Vec<ThreadActivity>,
        wsl_pending: &mut Vec<(TargetId, Option<Error>)>,
        kept_host_models: &mut Vec<KeptHostModel>,
        draft: &mut Draft,
    ) -> (
        Vec<RemoteHost>,
        Vec<RemotePlan>,
        Vec<(TargetId, RestartKind)>,
    ) {
        let RemotesInput {
            request,
            followed,
            set,
            local,
            dest,
            home,
            session,
            processes,
            caps,
        } = i;
        let d = &self.deps;
        let mut wanted = request.targets.remotes.clone();
        if let Some(t) = &dest.rollback_remote
            && !wanted.contains(t)
        {
            wanted.push(t.clone());
        }
        if wanted.is_empty() {
            return (Vec::new(), Vec::new(), Vec::new());
        }
        let live: Vec<ProcessInfo> = processes
            .iter()
            .filter(|p| matches!(p.kind, superba_core::CodexProcessKind::RemoteLink { .. }))
            .cloned()
            .collect();
        let from_app = match session.filter(|s| s.cdp.is_some()) {
            Some(s) => {
                soft(draft, "remote hosts", d.app.remote_connections(s).await).unwrap_or_default()
            }
            None => Vec::new(),
        };
        // Only hosts the desktop app knows; ssh config entries alone are never
        // switched (v0.3).
        let hosts: Vec<RemoteHost> = soft(
            draft,
            "remote hosts",
            d.remote.discover(home, &from_app, &live).await,
        )
        .unwrap_or_default()
        .into_iter()
        .filter(|h| h.is_app_known() && h.is_listed())
        .collect();

        let mut plans = Vec::new();
        let mut restarts = Vec::new();
        let mut shared = Vec::new();
        let mut used_hosts = Vec::new();
        for tid in wanted {
            let unavailable = |detail: String| RestartKind::Blocked {
                reasons: vec![BlockReason::UnsupportedTarget { detail }],
            };
            let Some(host) = hosts.iter().find(|h| h.target_id == tid).cloned() else {
                if followed.contains(&tid) {
                    // A followed host the app no longer knows is skipped quietly.
                    draft.info(
                        text("switch.hosts.follow_missing")
                            .arg_text("host", superba_core::target_title(&tid)),
                    );
                    continue;
                }
                let detail = "host not found".to_owned();
                draft.warn(
                    text("switch.warn.remote_unavailable")
                        .arg_text("host", superba_core::target_title(&tid))
                        .arg("detail", &detail),
                );
                restarts.push((tid, unavailable(detail)));
                continue;
            };
            if !host.is_managed() {
                // A remote-control device or a WSL distribution: never reached over
                // SSH (user bug 36). A 0.1.0 Superba let it be followed.
                let note = text("switch.hosts.not_ssh")
                    .arg_text("host", host.title())
                    .arg_text("kind", host.kind.text());
                if followed.contains(&tid) {
                    draft.info(note);
                } else {
                    let detail = note.render_fallback();
                    draft.warn(note);
                    restarts.push((tid, unavailable(detail)));
                }
                continue;
            }
            if dest.rollback_remote.as_ref() == Some(&tid) {
                used_hosts.push(host.clone());
                restarts.push((tid, decide_remote(host.host_id.as_deref(), &[])));
                continue;
            }
            let wsl = host.kind == superba_core::HostKind::Wsl;
            // Taken in automatically (the default follow, a restore of a
            // distribution Superba wrote), not because the user turned it on.
            let by_default = wsl && followed.contains(&tid) && !crate::wsl::follow_on(set, &host);
            // Uninstall removes Superba's changes everywhere, so it starts a
            // stopped distribution Superba wrote; nothing else does.
            let uninstall = matches!(request.intent, SwitchIntent::Uninstall { .. });
            if wsl
                && followed.contains(&tid)
                && host.wsl.as_ref().and_then(superba_core::WslDistro::running) == Some(false)
                && !(uninstall && d.remote.written(&host).await.unwrap_or(false))
            {
                // Never started by a switch (user bug 54): it is updated by the
                // next switch that finds it running, or on demand.
                if self.wsl_worth_updating(set, &host).await {
                    draft.info(text("switch.wsl.stopped_pending").arg_text("host", host.title()));
                    wsl_pending.push((tid, None));
                } else {
                    draft.info(text("switch.wsl.stopped_skipped").arg_text("host", host.title()));
                }
                continue;
            }
            let state = match d.remote.probe(&host).await {
                Ok(s) => s,
                Err(e) if by_default => {
                    // A distribution that does not start is skipped, not failed.
                    draft.info(
                        text("switch.wsl.unavailable")
                            .arg_text("host", host.title())
                            .arg("detail", e.detail()),
                    );
                    // A running distribution that could not be probed must
                    // remain visible as pending after the local switch.
                    wsl_pending.push((tid, Some(e)));
                    continue;
                }
                Err(e) => {
                    draft.warn(
                        text("switch.warn.remote_unavailable")
                            .arg("host", &host.label)
                            .arg("detail", e.to_string()),
                    );
                    used_hosts.push(host.clone());
                    restarts.push((tid, unavailable(e.to_string())));
                    continue;
                }
            };
            if wsl && let Some(how) = state.login_fallback.as_deref() {
                draft
                    .warn(text(crate::wsl::login_fallback_key(how)).arg_text("host", host.title()));
            }
            if by_default && !crate::wsl::has_codex(&state) {
                // Nothing in this distribution reads a Codex home.
                draft.info(text("switch.wsl.no_codex").arg_text("host", host.title()));
                continue;
            }
            used_hosts.push(host.clone());
            let gate = rules::gate_versions(
                &[VersionedConsumer {
                    label: host.label.clone(),
                    role: ConsumerRole::Remote,
                    version: state.codex_version.clone(),
                }],
                caps,
            );
            self.unknown_versions(&gate.unknown, request, draft);
            if state.shared_home_suspected() {
                shared.push(tid.clone());
            }
            // SSH hosts are never routed through the local router; a WSL
            // distribution is when it can reach it (user bug 45).
            let Some(base) = dest.remote_resolved.as_ref().or(dest.resolved.as_ref()) else {
                restarts.push((tid, unavailable("nothing to apply".into())));
                continue;
            };
            let (resolved, scope, kept) = if wsl {
                self.wsl_resolution(set, local, base, dest, &host, &state, draft)
                    .await
            } else {
                let (r, s) = remote_resolution(base, followed.contains(&tid));
                (r, s, None)
            };
            match d.remote.plan_apply_scoped(&host, &resolved, scope).await {
                Ok(p) if by_default && p.blocked == [BlockReason::NoBaseline] => {
                    // Superba never wrote this distribution: nothing to restore.
                    draft
                        .info(text("switch.wsl.nothing_to_restore").arg_text("host", host.title()));
                    used_hosts.retain(|h| h.target_id != tid);
                }
                Ok(mut p) => {
                    for b in gate.blocks {
                        if !p.blocked.contains(&b) {
                            p.blocked.push(b);
                        }
                    }
                    if host.host_id.is_none() && p.blocked.is_empty() {
                        draft.warn(text("switch.warn.remote_no_host_id").arg("host", &host.label));
                    }
                    if let Some(a) = soft(
                        draft,
                        "remote conversations",
                        d.remote.turn_activity(&host).await,
                    ) {
                        active_threads.extend(a.busy);
                    }
                    if wsl {
                        kept_host_models.push(KeptHostModel {
                            target_id: tid.clone(),
                            codex_home: state.codex_home.clone(),
                            model: kept,
                        });
                    }
                    restarts.push((
                        tid,
                        rules::decide_remote_probed(
                            host.host_id.as_deref(),
                            &p.blocked,
                            &state.app_server_pids,
                        ),
                    ));
                    draft.warnings.extend(p.warnings.iter().cloned());
                    plans.push(p);
                }
                Err(e) => {
                    draft.warn(
                        text("switch.warn.remote_unavailable")
                            .arg("host", &host.label)
                            .arg("detail", e.to_string()),
                    );
                    restarts.push((tid, unavailable(e.to_string())));
                }
            }
        }
        if !shared.is_empty() && !request.accept_shared_home {
            draft
                .choices
                .push(PlanChoice::SharedHome { targets: shared });
        }
        (used_hosts, plans, restarts)
    }

    /// Notes on the Codex processes a switch leaves running. `pat_terminals`:
    /// the plan already says that Codex must start in a new terminal, so the
    /// note that reopening one is enough is left out.
    fn consumer_warnings(
        &self,
        restarts: &[superba_core::ConsumerRestart],
        pat_terminals: bool,
        draft: &mut Draft,
    ) {
        for r in restarts {
            match r.consumer {
                superba_core::ConsumerKind::CliProcesses
                    if !r.pids.is_empty() && !pat_terminals =>
                {
                    draft.info(text("switch.warn.cli_processes").arg("count", r.pids.len()));
                }
                // GH#4: an editor's extension keeps its Codex (and so the
                // previous configuration) until the editor restarts it.
                superba_core::ConsumerKind::IdeAppServers if !r.pids.is_empty() => {
                    draft.info(text("switch.warn.ide_processes").arg("count", r.pids.len()));
                }
                superba_core::ConsumerKind::CliDaemon => {
                    draft.info(text("switch.warn.daemon_running"));
                }
                _ => {}
            }
        }
    }

    fn restart_notes(&self, primary: &RestartKind, draft: &mut Draft) {
        if let RestartKind::FullAppRestart {
            reason: superba_core::FullRestartReason::NoCdp,
        } = primary
        {
            draft.info(text("switch.warn.app_not_ours"));
        }
    }
}

impl Switcher {
    /// What a WSL distribution gets from a local destination (user bug 45):
    /// connection and settings, like this computer. Router mode routes it when
    /// it reaches the router (else direct, with the reason); the settings are
    /// the profile's, filtered for the distribution's Codex; a restore restores
    /// both key families. A local model catalog file is not written there. The
    /// model its Codex runs with stays across a change of authentication by
    /// its own decision (user bug 63); the third value is the model kept.
    #[allow(clippy::too_many_arguments)]
    async fn wsl_resolution(
        &self,
        set: &ProfileSet,
        local_state: &ConfigState,
        base: &ResolvedProfile,
        dest: &Dest,
        host: &RemoteHost,
        state: &superba_core::RemoteState,
        draft: &mut Draft,
    ) -> (
        ResolvedProfile,
        superba_core::RemoteApplyScope,
        Option<String>,
    ) {
        let mut resolved = base.clone();
        // This computer's model value when the distribution is routed like it
        // and that value is the model kept here.
        let mut local_kept = None;
        if let ResolvedMode::Token { .. } = resolved.mode {
            if dest.routed
                && let Some(local) = dest.resolved.as_ref()
            {
                match self.wsl_route(host, state).await {
                    crate::wsl::WslRoute::Routed { origin, token } => {
                        resolved = crate::wsl::routed(local, &origin, &token);
                        if dest.kept_model {
                            local_kept = resolved.model.model.take();
                            resolved.model.model = base.model.model.clone();
                        }
                        draft.info(
                            text("switch.wsl.routed")
                                .arg_text("host", host.title())
                                .arg("address", origin.as_str()),
                        );
                    }
                    crate::wsl::WslRoute::Direct { reason } => draft.warn(reason),
                }
            }
            let (settings, notes) = self.wsl_settings(set, &resolved, host, state);
            resolved.settings = settings;
            draft.warnings.extend(notes);
        } else {
            resolved.settings = Default::default();
        }
        if resolved.model_catalog.take().is_some() {
            draft.info(text("switch.wsl.no_model_catalog").arg_text("host", host.title()));
        }
        let kept = self
            .keep_host_model(
                set,
                local_state,
                base,
                dest,
                host,
                state,
                local_kept,
                &mut resolved,
                draft,
            )
            .await;
        (resolved, superba_core::RemoteApplyScope::Both, kept)
    }

    /// Keep the model a distribution's Codex runs with ([`crate::model_keep`],
    /// user bug 63): written to `resolved` and named in the plan for that
    /// distribution. `local_kept` is this computer's kept value when the
    /// distribution is routed like it (a tier-suffixed name stays as it is).
    #[allow(clippy::too_many_arguments)]
    async fn keep_host_model(
        &self,
        set: &ProfileSet,
        local_state: &ConfigState,
        base: &ResolvedProfile,
        dest: &Dest,
        host: &RemoteHost,
        state: &superba_core::RemoteState,
        local_kept: Option<String>,
        resolved: &mut ResolvedProfile,
        draft: &mut Draft,
    ) -> Option<String> {
        let site = dest.site.as_ref()?;
        let direct_key = match &base.mode {
            ResolvedMode::Token { key, .. } => Some(key),
            _ => None,
        };
        // Routed: the distribution's endpoints are the router's, not the line's.
        let routed = match (&base.mode, &resolved.mode) {
            (
                ResolvedMode::Token { endpoints: b, .. },
                ResolvedMode::Token { endpoints: r, .. },
            ) => b.openai_base_url != r.openai_base_url,
            _ => false,
        };
        let decision = self
            .plan_host_model_keep(crate::model_keep::HostKeepInput {
                host,
                state,
                site,
                local: local_state,
                set,
                resolved,
                direct_key,
                routed,
            })
            .await;
        match decision {
            crate::model_keep::KeepDecision::Nothing => None,
            crate::model_keep::KeepDecision::Note(n) => {
                draft.warnings.push(crate::model_keep::on_host(host, n));
                None
            }
            crate::model_keep::KeepDecision::Keep { model, notice } => {
                let value = match local_kept {
                    Some(l) if crate::model_keep::kept_base(site, &l) == model => l,
                    _ => model,
                };
                resolved.model.model = Some(value.clone());
                draft
                    .warnings
                    .push(crate::model_keep::on_host(host, notice));
                Some(value)
            }
        }
    }
}

/// What [`Switcher::plan_remotes`] plans from.
struct RemotesInput<'a> {
    request: &'a SwitchRequest,
    followed: &'a [TargetId],
    set: &'a ProfileSet,
    /// This computer's home now.
    local: &'a ConfigState,
    dest: &'a Dest,
    home: &'a CodexHome,
    session: Option<&'a AppSession>,
    processes: &'a [ProcessInfo],
    caps: &'a [VersionCapability],
}

/// What a switch to a personal access token means for terminals that are open
/// now (`origin`: the auth address it persists). Codex reads
/// `CODEX_AUTHAPI_BASE_URL` only from its environment and shows the sign-in
/// screen without it; a terminal gets a new value only from Superba's shell
/// hook (rc blocks that carry it: [`superba_core::env::SCOPE_OPEN_SHELLS`]), or
/// when it is opened after the switch. `None`: open terminals follow.
fn pat_terminal_note(env: &EnvPlan, origin: &str) -> Option<LocalizedText> {
    let has = |key: &str| env.scope_notes.iter().any(|n| n.key == key);
    if has(superba_core::env::SCOPE_OPEN_SHELLS) {
        None
    } else if has(superba_core::env::SCOPE_WINDOWS_TERMINAL) {
        Some(text("switch.warn.pat_terminals_windows").arg("origin", origin))
    } else if has(superba_core::env::SCOPE_NEW_SHELLS) {
        Some(text("switch.warn.pat_terminals").arg("origin", origin))
    } else {
        None
    }
}

/// What a remote host gets from a local destination (v0.3): a token or official
/// switch changes only its connection (routing and auth keys, always direct; no
/// settings, model catalog, speed tier or context keys). A restore changes only
/// the connection of a host that merely follows this computer (`followed`), so
/// the settings synced there stay; a host the user selected gets both key
/// families restored.
pub(crate) fn remote_resolution(
    base: &ResolvedProfile,
    followed: bool,
) -> (ResolvedProfile, superba_core::RemoteApplyScope) {
    let mut resolved = base.clone();
    // Remote hosts and WSL distributions take the key as an API key: a
    // personal access token is used on this computer only.
    if let ResolvedMode::Token {
        auth, endpoints, ..
    } = &mut resolved.mode
        && *auth == AuthMode::Pat
    {
        *auth = AuthMode::ApiKey;
        endpoints.chatgpt_base_url = None;
        endpoints.authapi_origin = None;
    }
    match resolved.mode {
        ResolvedMode::Token { .. }
        | ResolvedMode::Official
        | ResolvedMode::ChatGptAccount { .. } => {
            resolved.settings = Default::default();
            resolved.model_catalog = None;
            resolved.model.speed = None;
            resolved.model.context_window = None;
            resolved.model.auto_compact = None;
            (resolved, superba_core::RemoteApplyScope::Connection)
        }
        _ if followed => (resolved, superba_core::RemoteApplyScope::Connection),
        _ => (resolved, superba_core::RemoteApplyScope::Both),
    }
}

/// Persisted values that existed before Superba (baseline env snapshots).
fn snapshots(r: &superba_core::EnvReport) -> Vec<EnvSnapshot> {
    r.persisted
        .iter()
        .filter(|p| !p.managed)
        .map(|p| EnvSnapshot {
            location: p.location.clone(),
            value: p.value.clone(),
        })
        .collect()
}

/// The provider segments the router puts before a model name it publishes for
/// one member (`krill/gpt-6.1-sol`, catalog mode "prefixed"): the names saved
/// for the members, and what the router derives for a member without one (its
/// ASCII name, the main part of its lines' domain, its member id).
/// [`strip_router_prefix`] also accepts the router's `-provider` and `-<n>`
/// variants of these.
pub fn router_prefixes(set: &ProfileSet, sites: &[Site]) -> BTreeSet<String> {
    use superba_router::members::router_id;
    use superba_router::merged_catalog::{domain_slug, provider_slug};
    let catalog = &set.settings.router.catalog;
    let mut out: BTreeSet<String> = catalog.provider_slugs.values().cloned().collect();
    for p in &set.profiles {
        let id = router_id(p.id.as_str());
        if !set.settings.router.members.contains(&p.id) && !catalog.provider_slugs.contains_key(&id)
        {
            continue;
        }
        out.insert(id);
        let name = p.name.trim();
        if name.is_ascii() {
            out.insert(provider_slug(name));
        }
        if let Some(site) = sites.iter().find(|s| s.id == p.site_id) {
            out.extend(
                site.lines
                    .iter()
                    .filter_map(|l| domain_slug(l.origin.url())),
            );
        }
    }
    out.retain(|s| !s.is_empty());
    out
}

/// The model behind a router provider segment (`krill/gpt-6.1-sol` ->
/// `gpt-6.1-sol`) when the segment is one of `prefixes` (or the router's
/// `-provider` / `-<n>` variant of one). Model ids of their own may contain
/// `/` (`openai/gpt-oss`), so an unknown segment is never removed.
pub fn strip_router_prefix<'a>(model: &'a str, prefixes: &BTreeSet<String>) -> Option<&'a str> {
    let (segment, bare) = model.split_once('/')?;
    if bare.trim().is_empty() {
        return None;
    }
    let numbered = segment
        .rsplit_once('-')
        .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .map_or(segment, |(base, _)| base);
    let known = [segment, numbered]
        .into_iter()
        .flat_map(|s| [s, s.strip_suffix("-provider").unwrap_or(s)])
        .any(|s| prefixes.contains(s));
    known.then_some(bare)
}

/// Up to three replacement models: the model itself when `current` names it
/// through a router provider (`<provider>/<model>`, what Codex keeps after a
/// prefixed model was picked while the router was on; user bug 103: turning
/// the router off replaced `provider/gpt-6.1-sol` with the line's first model),
/// then the same family (text before the last `-`), then the catalog order.
pub fn suggest_models<'a>(current: &str, catalog: impl Iterator<Item = &'a str>) -> Vec<String> {
    let all: Vec<&str> = catalog.collect();
    let bare = current.split_once('/').map_or(current, |(_, m)| m);
    let family = bare.rsplit_once('-').map_or(bare, |(f, _)| f);
    let mut out: Vec<String> = Vec::new();
    if bare != current && all.contains(&bare) {
        out.push(bare.to_owned());
    }
    out.extend(
        all.iter()
            .filter(|m| m.starts_with(family) && **m != bare)
            .map(|m| (*m).to_owned()),
    );
    for m in &all {
        if out.len() >= 3 {
            break;
        }
        if !out.iter().any(|o| o == m) {
            out.push((*m).to_owned());
        }
    }
    out.truncate(3);
    out
}

#[cfg(test)]
mod launch_tests {
    use super::*;

    #[test]
    fn root_and_safe_mode_always_disable_the_debugging_port() {
        for (safe_mode, is_root, expected) in [
            (false, false, CdpMode::Auto),
            (true, false, CdpMode::Disabled),
            (false, true, CdpMode::Disabled),
            (true, true, CdpMode::Disabled),
        ] {
            assert_eq!(launch_cdp_mode(safe_mode, is_root), expected);
        }
    }
}

/// The one site whose consent may cover a restored plain-http `base`: the
/// only site with a line on that origin. A restore carries no site id, so when
/// several sites share the origin none of them is chosen; one site's consent
/// never covers another site's key.
pub(crate) fn plain_http_owner<'a>(sites: &'a [Site], base: &url::Url) -> Option<&'a Site> {
    let mut owners = sites.iter().filter(|site| {
        site.lines
            .iter()
            .any(|l| l.origin.url().origin() == base.origin())
    });
    match (owners.next(), owners.next()) {
        (Some(site), None) => Some(site),
        _ => None,
    }
}

#[cfg(test)]
mod plain_http_owner_tests {
    use super::*;

    #[test]
    fn one_sites_consent_never_covers_another_site_on_the_same_origin() {
        let base = url::Url::parse("http://192.168.1.20:8080/v1").unwrap();
        let mut a = crate::new_compatible_site("a".into(), "A", &base).unwrap();
        a.allow_plain_http = true;
        let b = crate::new_compatible_site("b".into(), "B", &base).unwrap();
        // Alone, A owns its origin and its consent applies.
        let only_a = [a.clone()];
        let owner = plain_http_owner(&only_a, &base).unwrap();
        assert!(ResolvedEndpoints::for_site_base_url(owner, &base).is_ok());
        // With B (unconfirmed) on the same origin, in either order, nobody is
        // the owner: the strict rule refuses the plain-http endpoints.
        for sites in [[a.clone(), b.clone()], [b.clone(), a.clone()]] {
            assert!(plain_http_owner(&sites, &base).is_none());
            assert!(ResolvedEndpoints::for_base_url(&base).is_err());
        }
        // B alone stays unconfirmed.
        let only_b = [b];
        let owner = plain_http_owner(&only_b, &base).unwrap();
        assert!(ResolvedEndpoints::for_site_base_url(owner, &base).is_err());
    }
}
