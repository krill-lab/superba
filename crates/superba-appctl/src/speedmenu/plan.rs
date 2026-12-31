//! Find the gates Superba patches in the app's renderer bundle and build
//! patched copies of the module factories that hold them: the four speed-tier
//! gates ([`PatchSet::SpeedMenu`]), the Statsig gate of composer
//! predictions ([`PatchSet::Predictions`]), the app's translations
//! ([`PatchSet::Language`]) and its Statsig client ([`PatchSet::Features`]).
//!
//! The renderer (app 26.1103+) is an Rspack build. Chunks under
//! `webview/assets/` export `__webpack_modules__`, with factories written as
//! methods (`id(e,t,n){...}`) or parenthesized functions
//! (`id:(function(e,t,n){...})`, app 26.1120: about one factory in nine, a
//! chunk uses one form). The runtime copies them into its module table when
//! the chunk loads; `Function.prototype.toString` of a method includes its key,
//! that of a parenthesized function starts at `function`. The same module may
//! ship in several chunks. An entry chunk (`webview/assets/<id>.js`, holding
//! the runtime) starts with its own table instead, `var a,b,...,i={id(e,t,n)
//! {...},...}`, which the runtime reads directly: those modules are never
//! assigned, so they cannot be swapped, and a gate in one of them is not
//! patched (app 26.1209 moved the module of `setAppServices` there).
//!
//! The gates (verified on app 26.1106 to 26.1215) all compare the
//! sign-in method with a fixed list (`chatgpt`, `personalAccessToken`,
//! `amazonBedrock`), so an API-key sign-in never gets the speed tier:
//!
//! | Gate | What it decides |
//! |---|---|
//! | [`GateKind::UiAccess`] | the composer hook that yields `serviceTierAccess` (the speed menu, and the Speed row in Settings > General since 26.1212); from 26.1212 on the check is a function of the hook's module, called once per sign-in method; 26.1215 writes the hook's default host as the literal `"local"` |
//! | [`GateKind::Requirements`] | reading the service-tier requirements for a host |
//! | [`GateKind::QueueDefault`] | `readServiceTier`: whether the configured tier applies to a turn (26.1120 adds the thread's model provider as an argument) |
//! | [`GateKind::QueueExplicit`] | whether the tier chosen in the composer is sent with a turn |
//! | [`GateKind::ModelSpeed`] | (26.1212 and later) whether a model's last speed comes back when the composer switches to it; patched with the four where the build has it |
//!
//! From 26.1212 on the bundle calls the exports of its own modules as
//! `m.f(...)`, no longer `(0,m.f)(...)` (calls into CommonJS packages such
//! as React keep that form), so the rules accept both ([`CALLEE`]).
//!
//! Each patch keeps the original condition and adds `|| allow(host, method)`,
//! a call into the page policy Superba installs (API-key sign-ins on local
//! and SSH hosts, see `hook.js`). The Copilot checks in front of the queue
//! gates stay as they are. Each gate must match in exactly one module, and
//! the first four go together: when one is missing none is patched.
//!
//! Composer predictions ("cumberbatch", verified on app 26.1103 to 26.1215:
//! after an assistant reply the composer suggests the next message, Tab
//! accepts it) are behind the Statsig gate [`PREDICTION_GATE`] (a hashed
//! name) in the renderer, then behind the app's main process, which asks
//! chatgpt.com (`/wham/predictions/config`) whether they are on for the
//! signed-in ChatGPT account and runs them through Codex (`thread/sample`).
//! Superba can only reach the renderer: it forces the gate there and puts its
//! own prediction service in front of the main process's (`hook.js`): where
//! the main process gives no prediction (no ChatGPT sign-in, or the account is
//! not enabled), the service sends `thread/sample` through the window's
//! app-server client itself. Each of the three gate checks ([`GateKind::
//! PredictionSettings`], [`GateKind::PredictionLive`], [`GateKind::
//! PredictionComposer`]) is patched on its own when it matches in exactly one
//! module, as `(check||gate(id))`; the service swap where the window's
//! start-up code stores `appServices` ([`GateKind::PredictionServices`]; from
//! 26.1212 on in a module of its own, the services filtered to the main
//! process's RPC version: `setAppServices(r.M(await t.services,"public"))`)
//! and the client's registration ([`GateKind::PredictionClient`]) only
//! together.
//! The cloud-task variant of the gate (predictions computed by chatgpt.com for
//! cloud threads) is left alone.
//!
//! The same two hooks carry the durable guard ([`PatchSets::durable_guard`],
//! GitHub PR #41). In app 26.1123 and earlier the renderer asks the main
//! process again for the configured languages of every host
//! (`lsp.configuredLanguageIds`) each time the host's connection state
//! changes. For the cloud host `durable` the main process opens that
//! connection to answer. In an API-key session the connection fails at once
//! ("Sign in to ChatGPT to start a durable thread."), which changes the state
//! again. The loop runs thousands of times a second while Settings is open.
//! Up to 26.1201 the app also opens `durable` at start-up. App 26.1201 keys
//! the query on the connection's state instead. App 26.1204 also no longer
//! opens `durable` without a ChatGPT token. The plan records whether the
//! renderer still has the old query ([`Plan::durable_languages_loop`]). Only
//! then does the guard patch the two hooks. In an API-key session, the hook
//! answers that query itself for `durable` (see `hook.js`).
//!
//! The app's translations and its browser and Computer Use features hang on
//! Statsig too (verified on app 26.1123 and 26.1209). The renderer fetches its
//! values from `ab.chatgpt.com` in an API-key session (a ChatGPT sign-in gets
//! them from chatgpt.com after the sign-in). Where that host is unreachable,
//! as on many networks in mainland China, every flag reads as off. The app
//! then loads no translation, whatever its "App language" setting says.
//! Browser use in the in-app browser, Chrome control and Computer Use read as
//! "disabled by your organization or unavailable in your region", and the
//! reasoning-level settings are missing (from app 26.1218 on they show, without
//! Ultra; the in-app browser pane itself is not gated). It never tells its main process which features are on, so the
//! bundled plugins (the Browser plugin among them) are not installed either.
//! With the service reachable, an API-key sign-in gets all of them.
//!
//! [`GateKind::Language`] patches the provider of the app's messages (one
//! function): the layer parameter `enable_i18n` also reads as on when
//! `i18n()` says so, and an empty `localeOverride` (the app's own setting,
//! "Auto detect") takes `locale()`, the language the launch chose. Both
//! answer only in an API-key session (see `hook.js`). The app's own language
//! setting, when set, still wins. [`GateKind::StatsigClient`] passes the
//! renderer's Statsig client, where the app creates it, to `statsig()`. That
//! hook reads the session's sign-in method from the client's user (both sets
//! need it). For [`PatchSet::Features`] it also adds an override that
//! reads [`FEATURE_GATES`] as on while the client has no values from the
//! service (`NoValues`) and the user signed in with an API key. Statsig
//! reports such a value as recognized, as the app's checks require. A value
//! the service sent is never changed. The plan records which of those gates
//! the build checks ([`Plan::feature_gates`]).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use superba_core::LaunchLanguage;

use super::asar::Archive;
use super::jslex;

/// Version of the plan format and rules; a cached plan of another version is
/// computed again.
pub const PLAN_VERSION: u32 = 10;

/// Chunks larger than this are not considered (the largest app chunk is ~9 MB).
const CHUNK_LIMIT: u64 = 48 * 1024 * 1024;

/// Literal text every chunk holding a gate contains; chunks without any of
/// them are not lexed.
const CHUNK_ANCHORS: &[&str] = &[
    "serviceTierAccess",
    "personalAccessToken",
    "writeServiceTier",
    "submissionOptions",
    MODEL_SPEED_ANCHOR,
    PREDICTION_GATE_ARG,
    SERVICES_ANCHOR,
    SERVICES_HOST_ANCHOR,
    CLIENT_ANCHOR,
    LANGUAGES_ANCHOR,
    TRANSLATIONS_ANCHOR,
    STATSIG_ANCHOR,
];

/// The Statsig layer (hashed name) whose `enable_i18n` turns the app's
/// translations on, as the messages provider reads it.
const TRANSLATIONS_ANCHOR: &str = "(\"72216192\");";

/// Where the app creates its Statsig client.
const STATSIG_ANCHOR: &str = ".StatsigClient(";

/// The Statsig gates (hashed names) [`PatchSet::Features`] reads as on while
/// the app's Statsig client has no values. With the service reachable, an
/// API-key sign-in gets each of them (checked 2026-12 on app 26.1209; the
/// Ultra effort on 26.1218).
pub const FEATURE_GATES: &[(&str, &str)] = &[
    // Browser use in the in-app browser: the agent's control of it through
    // the bundled Browser plugin (Settings > Browser; "statsig-disabled"
    // without it). The pane itself is not gated.
    ("410262010", "browser use"),
    // Browser use's Tinysky option (`BROWSER_USE_TINYSKY_ENABLED` of the
    // plugin's `node_repl` runtime).
    ("1892382740", "browser use tinysky"),
    // Browser use in Chrome (Settings > Computer use > Google Chrome, the
    // extension). The app also sends its feature list to its main process
    // only once this gate is known; without that list it installs no
    // bundled plugin.
    ("410065390", "Chrome control"),
    // Computer Use (macOS and Windows; the app has none on Linux).
    ("1506311413", "computer use"),
    // Settings > General > Available reasoning levels and Persistent mode
    // (the levels Codex's `model/list` reports). Not gated from app 26.1218 on.
    ("3693343337", "reasoning levels"),
    // The Ultra effort (the app's multi-agent mode): without it the app drops
    // `ultra` from every model's efforts, in the composer and in the list
    // above, so the levels end at Max.
    ("1186680773", "Ultra effort"),
];

/// The key of the renderer's query for the languages configured on a host
/// (see [`Plan::durable_languages_loop`]).
const LANGUAGES_ANCHOR: &str = "\"lsp-configured-languages\"";

/// Where the window's start-up code stores the app's services (`appServices`,
/// a proxy of the main process's services): `(0,m.setAppServices)(await
/// m.appHost.services)`, the only call (app 26.1111 to 26.1209; 26.1212:
/// [`SERVICES_HOST_ANCHOR`]). The setter's own module is in the entry chunk
/// since app 26.1209, where it cannot be swapped.
const SERVICES_ANCHOR: &str = ".setAppServices)(await ";

/// The same call in app 26.1212 and later, written without `(0,...)`:
/// `l.setAppServices(r.M(await t.services,"public"))`.
const SERVICES_HOST_ANCHOR: &str = ".setAppServices(";

/// Where the speed remembered for a model is dropped for other sign-ins
/// (app 26.1212, see [`GateKind::ModelSpeed`]).
const MODEL_SPEED_ANCHOR: &str = "return{tier:null,owner:";

/// The end of the renderer's app-server request client constructor.
const CLIENT_ANCHOR: &str = ",this.getRequestRejection=";

/// The Statsig gate (hashed name) that turns composer predictions on in the
/// renderer.
pub const PREDICTION_GATE: &str = "4290031608";

/// [`PREDICTION_GATE`] as the last argument of a gate check.
const PREDICTION_GATE_ARG: &str = "\"4290031608\")";

/// The page policy checks the host ID and the sign-in method in `hook.js`.
fn allow(host: &str, method: &str) -> String {
    format!("globalThis.__superbaSpeedMenu?.allow?.({host},{method})===!0")
}

/// The page policy call of the prediction gate (`true` when the predictions
/// are forced, see `hook.js`).
fn force_gate() -> String {
    format!("globalThis.__superbaSpeedMenu?.gate?.(\"{PREDICTION_GATE}\")===!0")
}

/// The page policy call of the translations flag (`true` in an API-key
/// session when the launch chose a language, see `hook.js`).
const FORCE_I18N: &str = "globalThis.__superbaSpeedMenu?.i18n?.()===!0";

/// The page policy call of the language the launch chose (`undefined` when
/// it chose none or the session is not an API-key one, see `hook.js`).
const CHOSEN_LOCALE: &str = "globalThis.__superbaSpeedMenu?.locale?.()";

/// One of the patched gates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateKind {
    /// The speed menu in the composer.
    UiAccess,
    /// Service-tier requirements of a host.
    Requirements,
    /// The configured tier of a queued turn.
    QueueDefault,
    /// The tier chosen in the composer for a turn.
    QueueExplicit,
    /// The speed remembered per model, restored when the composer switches
    /// models (app 26.1212 and later; patched with the four above where the
    /// build has it).
    ModelSpeed,
    /// The "Show predictions" row in Settings > General.
    PredictionSettings,
    /// The prediction requested after each finished local turn (two checks in
    /// one function, before and after reading the thread).
    PredictionLive,
    /// The composer's prediction state (shows and requests predictions).
    PredictionComposer,
    /// The renderer's `appServices` as the window's start-up code stores them
    /// (Superba's own prediction service in front of the app's `cumberbatch`
    /// and, for the durable guard, its answer for `lsp`, see `hook.js`).
    PredictionServices,
    /// The renderer's app-server request client registers itself, so the
    /// hook can send local requests (prediction samples, the guard's check
    /// of the local sign-in).
    PredictionClient,
    /// The provider of the app's messages: the translations flag and the
    /// language shown while the app's own setting is on auto-detect.
    Language,
    /// The app's Statsig client, where the app creates it (the sign-in
    /// method for both sets, the feature-gate override).
    StatsigClient,
}

/// A group of gates turned on together by one setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatchSet {
    /// The app's speed menu with an API key (all four gates or none).
    SpeedMenu,
    /// Forced composer predictions (each check on its own).
    Predictions,
    /// The app's translations and the chosen language with an API key
    /// (needs [`GateKind::StatsigClient`] too).
    Language,
    /// The app's browser and Computer Use flags while Statsig has no values.
    Features,
}

/// Which patch sets a launch wants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PatchSets {
    /// [`PatchSet::SpeedMenu`].
    pub speed_menu: bool,
    /// [`PatchSet::Predictions`].
    pub predictions: bool,
    /// The durable guard: in an API-key session, the hook answers the
    /// renderer's language query for the `durable` host itself, on app builds
    /// whose renderer loops on it ([`Plan::durable_languages_loop`]).
    pub durable_guard: bool,
    /// [`PatchSet::Language`]: any choice but
    /// [`LaunchLanguage::Unchanged`].
    pub language: LaunchLanguage,
    /// [`PatchSet::Features`].
    pub features: bool,
}

impl PatchSets {
    /// The sets of a launch with the speed-menu and predictions settings.
    ///
    /// A launch with a personal access token gets none. That sign-in has
    /// the app's own speed menu and predictions, and app 26.1123 replaces
    /// the first window once the account is confirmed, which the patches
    /// would not follow. Every other launch wants the guard. The plan drops
    /// it where the app no longer needs it, and the hook checks the sign-in
    /// method again on each call.
    pub fn for_launch(speed_menu: bool, predictions: bool, personal_access_token: bool) -> Self {
        let wanted = !personal_access_token;
        Self {
            speed_menu: speed_menu && wanted,
            predictions: predictions && wanted,
            durable_guard: wanted,
            ..Self::default()
        }
    }

    /// The sets of a launch with `options`: [`Self::for_launch`], and the
    /// language and features the launch asks for (none with a personal
    /// access token either).
    pub fn of_launch(options: &superba_core::LaunchOptions, personal_access_token: bool) -> Self {
        let mut sets = Self::for_launch(
            options.speed_menu,
            options.predictions,
            personal_access_token,
        );
        if !personal_access_token {
            sets.language = options.language;
            sets.features = options.features;
        }
        sets
    }

    /// Whether `set` is wanted.
    pub fn has(self, set: PatchSet) -> bool {
        match set {
            PatchSet::SpeedMenu => self.speed_menu,
            PatchSet::Predictions => self.predictions,
            PatchSet::Language => !self.language.is_unchanged(),
            PatchSet::Features => self.features,
        }
    }

    /// Any set is wanted.
    pub fn any(self) -> bool {
        self.speed_menu
            || self.predictions
            || self.durable_guard
            || self.has(PatchSet::Language)
            || self.features
    }
}

impl GateKind {
    /// The speed-menu gates.
    pub const SPEED_MENU: [GateKind; 4] = [
        GateKind::UiAccess,
        GateKind::Requirements,
        GateKind::QueueDefault,
        GateKind::QueueExplicit,
    ];
    /// The prediction checks.
    pub const PREDICTIONS: [GateKind; 5] = [
        GateKind::PredictionSettings,
        GateKind::PredictionLive,
        GateKind::PredictionComposer,
        GateKind::PredictionServices,
        GateKind::PredictionClient,
    ];

    /// Every gate, in the order reasons are reported.
    pub const ALL: [GateKind; 12] = [
        GateKind::UiAccess,
        GateKind::Requirements,
        GateKind::QueueDefault,
        GateKind::QueueExplicit,
        GateKind::ModelSpeed,
        GateKind::PredictionSettings,
        GateKind::PredictionLive,
        GateKind::PredictionComposer,
        GateKind::PredictionServices,
        GateKind::PredictionClient,
        GateKind::Language,
        GateKind::StatsigClient,
    ];

    /// Gates that are only patched together (the service needs the client and
    /// the other way round).
    const PAIRED: [(GateKind, GateKind); 1] =
        [(GateKind::PredictionServices, GateKind::PredictionClient)];

    /// Gates that need another one: the language asks the Statsig client for
    /// the sign-in method.
    const NEEDS: [(GateKind, GateKind); 1] = [(GateKind::Language, GateKind::StatsigClient)];

    /// The set the gate belongs to.
    pub fn set(self) -> PatchSet {
        match self {
            GateKind::UiAccess
            | GateKind::Requirements
            | GateKind::QueueDefault
            | GateKind::QueueExplicit
            | GateKind::ModelSpeed => PatchSet::SpeedMenu,
            GateKind::PredictionSettings
            | GateKind::PredictionLive
            | GateKind::PredictionComposer
            | GateKind::PredictionServices
            | GateKind::PredictionClient => PatchSet::Predictions,
            GateKind::Language => PatchSet::Language,
            GateKind::StatsigClient => PatchSet::Features,
        }
    }

    /// Matches the module holding the gate must have.
    fn hits_per_module(self) -> usize {
        match self {
            GateKind::PredictionLive => 2,
            _ => 1,
        }
    }

    /// The snake_case name (`ui_access`).
    pub fn name(self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default()
    }
}

/// A patched module factory, written as an object property.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchedModule {
    /// The module id as written in the chunk (an identifier, a number or a
    /// quoted string).
    pub key: String,
    /// The id as the runtime sees it (property name).
    pub id: String,
    /// Length of the original factory source in UTF-16 code units (what
    /// `Function.prototype.toString().length` reports in the page).
    pub original_len: usize,
    /// FNV-1a (32-bit) of the original source's UTF-16 code units.
    pub original_fnv: u32,
    /// The patched property source, including the module key.
    pub source: String,
    /// Gates patched in it.
    pub gates: Vec<GateKind>,
}

/// What Superba patches in one app build.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// [`PLAN_VERSION`].
    pub version: u32,
    /// The patched modules; each holds gates of one [`PatchSet`].
    pub modules: Vec<PatchedModule>,
    /// Why gates are not patched (`ui_access: 0 matches`), per set; empty
    /// when every gate is.
    #[serde(default)]
    pub skipped: BTreeMap<PatchSet, String>,
    /// The renderer asks for a host's configured languages again on every
    /// change of the host's connection state. Its query key is the
    /// connection's `revision$` (app 26.1123 and earlier, see the module
    /// documentation). Where it is, [`PatchSets::durable_guard`] patches the
    /// services and client hooks.
    #[serde(default)]
    pub durable_languages_loop: bool,
    /// The [`FEATURE_GATES`] this build checks (as `"id")` in a renderer
    /// chunk), in that order.
    #[serde(default)]
    pub feature_gates: Vec<String>,
}

impl Plan {
    /// Whether the durable guard runs with `sets`: the launch wants it and
    /// this renderer has the loop.
    pub fn durable_guard(&self, sets: PatchSets) -> bool {
        sets.durable_guard && self.durable_languages_loop
    }

    /// Whether a launch with `sets` patches `gate`: the gates of its sets,
    /// and the services and client hooks for the durable guard.
    fn wants(&self, sets: PatchSets, gate: GateKind) -> bool {
        sets.has(gate.set())
            || self.durable_guard(sets)
                && matches!(
                    gate,
                    GateKind::PredictionServices | GateKind::PredictionClient
                )
            || gate == GateKind::StatsigClient && sets.has(PatchSet::Language)
    }

    /// Whether the plan patches `gate`.
    pub fn patches(&self, gate: GateKind) -> bool {
        self.modules.iter().any(|m| m.gates.contains(&gate))
    }

    /// The plan restricted to `sets`, or why it has nothing for them.
    pub fn select(&self, sets: PatchSets) -> std::result::Result<Plan, NoPlan> {
        let modules: Vec<PatchedModule> = self
            .modules
            .iter()
            .filter(|m| m.gates.iter().any(|gate| self.wants(sets, *gate)))
            .cloned()
            .collect();
        let skipped: BTreeMap<PatchSet, String> = self
            .skipped
            .iter()
            .filter(|(s, _)| sets.has(**s))
            .map(|(s, r)| (*s, r.clone()))
            .collect();
        if modules.is_empty() {
            let reason = if skipped.is_empty() {
                "nothing to patch".to_owned()
            } else {
                skipped.values().cloned().collect::<Vec<_>>().join(", ")
            };
            return Err(NoPlan {
                version: self.version,
                reason,
            });
        }
        Ok(Plan {
            version: self.version,
            modules,
            skipped,
            durable_languages_loop: self.durable_languages_loop,
            feature_gates: self.feature_gates.clone(),
        })
    }

    /// The modules whose patching means the window is ready: those of the
    /// four speed-menu gates (loaded at start; not the speed remembered per
    /// model), else the live prediction check's, else all.
    pub fn settle_ids(&self) -> Vec<String> {
        let ids = |pred: &dyn Fn(&PatchedModule) -> bool| -> Vec<String> {
            let mut v: Vec<String> = self
                .modules
                .iter()
                .filter(|m| pred(m))
                .map(|m| m.id.clone())
                .collect();
            v.dedup();
            v
        };
        let speed = ids(&|m| m.gates.iter().any(|g| GateKind::SPEED_MENU.contains(g)));
        if !speed.is_empty() {
            return speed;
        }
        let live = ids(&|m| m.gates.contains(&GateKind::PredictionLive));
        if !live.is_empty() {
            return live;
        }
        ids(&|_| true)
    }
}

/// Why there is no plan for an app build.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoPlan {
    /// [`PLAN_VERSION`].
    pub version: u32,
    /// Short reason code with detail, e.g. `ui_access: 0 matches`.
    pub reason: String,
}

/// FNV-1a (32-bit) over UTF-16 code units, as `hook.js` computes it.
pub fn fnv1a_utf16(text: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for unit in text.encode_utf16() {
        hash ^= u32::from(unit);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// A module factory found in a chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Factory<'a> {
    /// The key as written (`ipV4`, `123`, `"x"`).
    pub key: &'a str,
    /// The factory source as returned by `Function.prototype.toString`.
    pub source: &'a str,
    parenthesized: bool,
    entry: bool,
}

impl Factory<'_> {
    /// Whether the factory is in an entry chunk's own table, which the
    /// runtime reads without assigning it (it cannot be swapped).
    pub fn in_entry_table(&self) -> bool {
        self.entry
    }

    /// The property name the key defines.
    pub fn id(&self) -> String {
        let k = self.key;
        if k.len() >= 2 && (k.starts_with('"') || k.starts_with('\'')) {
            k[1..k.len() - 1].to_owned()
        } else {
            k.to_owned()
        }
    }

    /// Put the patched function back in its module-table property.
    fn patched_property(&self, source: String) -> String {
        if self.parenthesized {
            format!("{}:({source})", self.key)
        } else {
            source
        }
    }
}

/// An entry chunk's own module table: the chunk starts by declaring the
/// runtime's variables, the first one with a value being the table
/// (`var e,a,...,i={`).
static ENTRY_TABLE: LazyLock<Regex> = LazyLock::new(|| re(r"\A\s*var (?:ID,)*ID=\{"));

/// Where the module table of a chunk starts (its `{`) and whether it is an
/// entry chunk's own table.
fn module_table(text: &str) -> Option<(usize, bool)> {
    const MARKER: &str = "__webpack_modules__={";
    if let Some(at) = text.find(MARKER) {
        return Some((at + MARKER.len() - 1, false));
    }
    Some((ENTRY_TABLE.find(text)?.end() - 1, true))
}

/// The module factories of an Rspack chunk (`export const
/// __webpack_modules__={...}`, or an entry chunk's own `var ...,i={...}`),
/// or `None` when the chunk has another shape or a factory this module
/// cannot delimit.
pub fn chunk_factories(text: &str) -> Option<Vec<Factory<'_>>> {
    let (start, entry) = module_table(text)?;
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = start + 1;
    loop {
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if *bytes.get(i)? == b'}' {
            return Some(out);
        }
        let key_start = i;
        match bytes[i] {
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while *bytes.get(i)? != quote {
                    if bytes[i] == b'\\' {
                        return None;
                    }
                    i += 1;
                }
                i += 1;
            }
            _ => {
                while bytes
                    .get(i)
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$')
                {
                    i += 1;
                }
            }
        }
        if i == key_start {
            return None;
        }
        let key = &text[key_start..i];
        const FUNCTION_PREFIX: &[u8] = b":(function";
        let parenthesized = bytes[i..].starts_with(FUNCTION_PREFIX);
        let (source_start, params_start) = if parenthesized {
            (i + 2, i + FUNCTION_PREFIX.len())
        } else {
            (key_start, i)
        };
        let close_paren = jslex::matching_paren(bytes, params_start)?;
        let close = jslex::matching_brace(bytes, close_paren + 1)?;
        i = close + 1;
        if parenthesized {
            if bytes.get(i) != Some(&b')') {
                return None;
            }
            i += 1;
        }
        out.push(Factory {
            key,
            source: &text[source_start..=close],
            parenthesized,
            entry,
        });
        match bytes.get(i)? {
            b',' => i += 1,
            b'}' => return Some(out),
            _ => return None,
        }
    }
}

/// An identifier in minified output.
const ID: &str = r"[A-Za-z_$][A-Za-z0-9_$]*";

/// A call's callee that is a module export: `(0,m.f)` up to app 26.1209,
/// `m.f` from 26.1212 on (the bundler stopped wrapping calls of the
/// renderer's own modules; calls into CommonJS packages keep `(0,m.f)`).
const CALLEE: &str = r"(?:\(0,[A-Za-z_$][A-Za-z0-9_$]*\.[A-Za-z_$][A-Za-z0-9_$]*\)|[A-Za-z_$][A-Za-z0-9_$]*\.[A-Za-z_$][A-Za-z0-9_$]*)";

/// What may precede a gate that starts with [`CALLEE`]: not part of an
/// identifier or a member expression, so `m.f(...)` is never matched inside
/// `x.m.f(...)`.
const BEFORE_CALLEE: &str = r"[^A-Za-z0-9_$.]";

/// `pattern` with `CALLEE`, `NOTMEMBER` and `ID` expanded.
fn re(pattern: &str) -> Regex {
    Regex::new(
        &pattern
            .replace("CALLEE", CALLEE)
            .replace("NOTMEMBER", BEFORE_CALLEE)
            .replace("ID", ID),
    )
    .expect("valid gate pattern")
}

/// A rule: where to look (`anchor` with a window around it), what to match and
/// how to rewrite the `gate` capture.
struct Rule {
    kind: GateKind,
    anchor: &'static str,
    before: usize,
    after: usize,
    regex: &'static LazyLock<Regex>,
    /// Checks beyond the regex (same identifiers, declarations, context);
    /// `window` is the searched text, `at` the match start in it.
    accept: fn(&Captures<'_>, &str, usize) -> bool,
    /// The replacement for the `gate` capture.
    replace: fn(&Captures<'_>, &str, usize) -> Option<String>,
}

static UI_ACCESS: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"(?P<gate>(?P<p>ID)\?\.authMethod==="chatgpt"\|\|ID\?\.authMethod==="personalAccessToken"(?:\|\|ID\?\.authMethod==="[A-Za-z]\w*")*),"#,
        r#"(?P<m>ID)=(?P<p2>ID)\?\.authMethod\?\?null[;,][^{}]{0,300}?\{authMethod:(?P<m2>ID),hostId:(?P<h>ID)\}"#,
    ))
});

/// The composer hook of app 26.1212: the sign-in check is a function of its
/// module (`function s(e){return"chatgpt"===e||"personalAccessToken"===e||
/// ...}`, see [`UI_ACCESS_CHECK`]), called once per sign-in method and
/// memoized (`m[0]!==y?(l=s(y),m[0]=y,m[1]=l):l=m[1]`). The `gate` capture is
/// where the hook takes that value (`E=l`), the host is the hook's own
/// (`h=e?.hostId??p`; 26.1215: `p=e?.hostId??"local"`, the default written
/// out).
static UI_ACCESS_MEMO: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"(?P<h>ID)=ID\?\.hostId\?\?(?:ID|"[a-z]+"),(?P<v>ID)=CALLEE\((?P<h2>ID)\),(?P<y>ID)=(?P<v2>ID)\?\.authMethod;"#,
        r#"(?P<c>ID)\[\d+\]!==(?P<y2>ID)\?\((?P<l>ID)=(?P<check>ID)\((?P<y3>ID)\),(?P<c2>ID)\[\d+\]=(?P<y4>ID),"#,
        r#"(?P<c3>ID)\[(?P<slot>\d+)\]=(?P<l2>ID)\):(?P<l3>ID)=(?P<c4>ID)\[(?P<slot2>\d+)\];"#,
        r#"let (?P<gate>(?P<e>ID)=(?P<l4>ID)),(?P<m>ID)=(?P<v3>ID)\?\.authMethod\?\?null[;,][^{}]{0,300}?\{authMethod:(?P<m2>ID),hostId:(?P<h3>ID)\}"#,
    ))
});

/// The sign-in check [`UI_ACCESS_MEMO`] calls: `function s(e){return
/// "chatgpt"===e||"personalAccessToken"===e||"amazonBedrock"===e}`.
static UI_ACCESS_CHECK: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r#"function (?P<f>ID)\((?P<x>ID)\)\{return(?P<list>"chatgpt"===ID\|\|"personalAccessToken"===ID(?:\|\|"[A-Za-z]\w*"===ID)*)\}"#,
    )
});

/// Whether `check` is the sign-in check of [`UI_ACCESS_CHECK`], defined
/// before `at`.
fn ui_access_check_before(window: &str, at: usize, check: &str) -> bool {
    UI_ACCESS_CHECK
        .captures_iter(&window[..at])
        .any(|c| &c["f"] == check && all_same_after(&c["list"], "===", &c["x"]))
}

/// The speed remembered for a model (app 26.1212, `composer-speed-by-model`):
/// when the composer switches to a model, its last speed comes back only for
/// the sign-ins of the UI access check (`if(null==f||!d.U(l.authMethod))
/// return{tier:null,owner:a}`); an API key gets Standard. The host is the
/// one the requirements are read for next (`{hostId:t,authMethod:...}`).
static MODEL_SPEED: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"if\(null==ID\|\|!(?P<gate>CALLEE\((?P<a>ID)\.authMethod\))\)return\{tier:null,owner:ID\};"#,
        r#"let ID=\{hostId:(?P<h>ID),authMethod:(?P<a2>ID)\.authMethod\}"#,
    ))
});

static REQUIREMENTS: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"async function(?: ID)?\((?P<s>ID),(?P<h>ID)\)\{let (?P<a>ID)=await [^;{}]{1,80};"#,
        r#"if\((?P<gate>"chatgpt"!==ID&&"personalAccessToken"!==ID(?:&&"[A-Za-z]\w*"!==ID)*)\)return null;"#,
        r#".{0,240}?\.query\.setData\(ID(?:\.ID)?,\{authMethod:(?P<a2>ID),hostId:(?P<h2>ID)\}"#,
    ))
});

static QUEUE_DEFAULT: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"if\("local"===(?P<mgr>ID)\.getHostId\(\)&&await (?P<rt>ID)\.isUsingCopilotInference\(\)\)return!1;"#,
        r#"let (?P<r>ID)=await (?P<mgr2>ID)\.getAccount\(\{priority:"critical"\}\);"#,
        r#"return (?P<gate>ID\.account\?\.type==="chatgpt"(?:\|\|ID\.account\?\.type==="[A-Za-z]\w*")*)\}"#,
        r#"(?:,(?P<provider_mgr>ID)\.getThreadModelProvider\(ID\))?\)\},async writeServiceTier\("#,
    ))
});

static QUEUE_EXPLICIT: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"if\(null==(?P<o>ID)\.serviceTier\)return null;let\{account:(?P<acc>ID)\}=await (?P<mgr>ID)\.getAccount\(\{priority:"critical"\}\);"#,
        r#"return (?P<gate>ID\?\.type==="chatgpt"(?:\|\|ID\?\.type==="[A-Za-z]\w*")*)\?(?P<o2>ID)\.serviceTier:null"#,
    ))
});

static PREDICTION_SETTINGS: LazyLock<Regex> =
    LazyLock::new(|| re(r#"NOTMEMBER(?P<gate>CALLEE\("4290031608"\))"#));

/// The "Show predictions" row of app 26.1201 and later: an atom that reads
/// the gate, then the availability query (`cumberbatch-availability`, defined
/// just before it).
static PREDICTION_SETTINGS_ATOM: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"\(ID,\{get:(?P<g>ID)\}\)=>\{if\(!(?P<gate>(?P<g2>ID)\("search"===ID\?ID\.ID:ID\.ID,"4290031608"\))\)return null;"#,
        r#"let\{data:(?P<d>ID),isError:(?P<e>ID)\}=(?P<g3>ID)\((?P<q>ID)\);return!0!==(?P<d2>ID)\|\|(?P<e2>ID)\?null:ID\}"#,
    ))
});

static PREDICTION_LIVE: LazyLock<Regex> =
    LazyLock::new(|| re(r#"NOTMEMBER(?P<gate>CALLEE\(ID,"4290031608"\))"#));

static PREDICTION_COMPOSER: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"\(\{get:(?P<g>ID)\}\)=>(?P<gate>(?P<g2>ID)\(ID\.ID,"4290031608"\))"#,
        r#"&&CALLEE\((?P<g3>ID),CALLEE\(\)\.enabled\)&&null!=ID\.appServices\.cumberbatch\)"#,
    ))
});

static PREDICTION_SERVICES: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"\(0,(?P<m>ID)\.setAppHost\)\(\(0,ID\.ID\)\(ID\)\),"#,
        r#"\(0,(?P<m2>ID)\.setAppServices\)\((?P<gate>await (?P<m3>ID)\.appHost\.services)\)"#,
    ))
});

/// The window's start-up of app 26.1212: `async function(e){let t=a(e);
/// l.setAppHost(t),l.setAppServices(r.M(await t.services,"public"))}`, the
/// services first restricted to what the main process's RPC version offers
/// (the same object, returned); the `gate` capture is the whole argument.
static PREDICTION_SERVICES_HOST: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"async function\(ID\)\{let (?P<t>ID)=ID\(ID\);(?P<m>ID)\.setAppHost\((?P<t2>ID)\),"#,
        r#"(?P<m2>ID)\.setAppServices\((?P<gate>CALLEE\(await (?P<t3>ID)\.services,"[a-z]+"\))\)\}"#,
    ))
});

/// The client's message dispatcher is `dispatchMessage` up to app 26.1204,
/// `transport` from 26.1209 on (the same parameter, `null` when the client
/// cannot send). App 26.1215 adds parameters after the rejection getter, each
/// stored as a field of its own (`a` and `this.deleteCloudThread=a`): the
/// `gate` capture runs to the last of them, so the client registers itself
/// once it is complete.
static PREDICTION_CLIENT: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"constructor\((?P<h>ID),(?P<d>ID)=null,(?P<u>ID)=!1,(?P<r>ID)=\(\)=>void 0,(?P<i>ID)(?P<more>(?:,ID)*)\)\{"#,
        r#"(?P<gate>this\.hostId=(?P<h2>ID),this\.(?:dispatchMessage|transport)=(?P<d2>ID),this\.useHostRequestScheduler=(?P<u2>ID),"#,
        r#"this\.getThreadAccess=(?P<r2>ID),this\.getRequestRejection=(?P<i2>ID)(?P<more2>(?:,this\.ID=ID)*))\}"#,
    ))
});

/// The parameters after the rejection getter (`more`, `,a,b`) are stored in
/// the same order, each once (`more2`, `,this.x=a,this.y=b`), and are none of
/// the first five.
fn client_extra_fields(c: &Captures<'_>) -> bool {
    let params: Vec<&str> = c["more"].split(',').filter(|p| !p.is_empty()).collect();
    let stored: Vec<&str> = c["more2"]
        .split(",this.")
        .filter(|p| !p.is_empty())
        .filter_map(|p| p.split_once('=').map(|(_, value)| value))
        .collect();
    let mut all = vec![&c["h"], &c["d"], &c["u"], &c["r"], &c["i"]];
    all.extend(params.iter().copied());
    params == stored && distinct(&all)
}

/// The renderer's language query keyed on the host connection's `revision$`
/// (app 26.1123: `queryKey:["lsp-configured-languages",e,t(i.revision$)],
/// queryFn:null==n?r.hT:()=>n.configuredLanguageIds(e)`). App 26.1201 keys
/// it on `{connected: revision}` or `{offline: disconnectCount}` instead.
static LANGUAGES_LOOP: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"queryKey:\["lsp-configured-languages",(?P<h>ID),ID\(ID\.revision\$\)\],"#,
        r#"queryFn:null==(?P<s>ID)\?ID\.ID:\(\)=>(?P<s2>ID)\.configuredLanguageIds\((?P<h2>ID)\)"#,
    ))
});

/// Whether `text` (a renderer chunk) holds the language query of
/// [`LANGUAGES_LOOP`].
fn has_languages_loop(text: &str) -> bool {
    text.match_indices(LANGUAGES_ANCHOR).any(|(pos, _)| {
        let from = char_floor(text, pos.saturating_sub(16));
        let to = char_floor(text, (pos + 240).min(text.len()));
        LANGUAGES_LOOP
            .captures_iter(&text[from..to])
            .any(|c| c["h"] == c["h2"] && c["s"] == c["s2"])
    })
}

/// The provider of the app's messages (app 26.1123 to 26.1212): it reads the
/// layer's `enable_i18n` (default off) and picks the language from its
/// `localeOverride` prop (the app's own setting) first, then the layer's
/// `locale_source`. The `gate` capture runs from the flag to the check
/// whether the override is English.
static TRANSLATIONS: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"(?P<layer>ID)=CALLEE\("72216192"\);(?P<memo>ID)\[0\]!==(?P<layer2>ID)\?\((?P<t>ID)="#,
        r#"(?P<gate>(?P<flag>(?P<layer3>ID)\?\.get\("enable_i18n",!1\)),(?P<memo2>ID)\[0\]=(?P<layer4>ID),(?P<memo3>ID)\[1\]=(?P<t2>ID)\):(?P<t3>ID)=(?P<memo4>ID)\[1\];"#,
        r#"let (?P<on>ID)=(?P<t4>ID),(?P<src>ID)=(?P<layer5>ID)\?\.get\("locale_source","IDE"\),"#,
        r#"(?P<ide>ID)=(?P<info>ID)\?\.ideLocale,(?P<sys>ID)=(?P<info2>ID)\?\.systemLocale,"#,
        r#"(?P<eng>ID)=CALLEE\((?P<ovr>ID)\));(?P<label>ID):\{if\((?P<ovr2>ID)\)\{(?P<n>ID)=(?P<ovr3>ID);break (?P<label2>ID)\}"#,
    ))
});

/// The factory the app creates its Statsig client with (app 26.1123 to
/// 26.1212): `function f(e,t,n,r){return new c.StatsigClient(e,t,n)}`.
static STATSIG_CLIENT: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"function (?P<f>ID)\((?P<a>ID),(?P<b>ID),(?P<c>ID),ID\)\{"#,
        r#"return (?P<gate>new ID\.StatsigClient\((?P<a2>ID),(?P<b2>ID),(?P<c2>ID)\))\}"#,
    ))
});

/// The provider's props are bound in the `let` statement the match is part
/// of (`let ...,{children:R,localeOverride:N,initialMessages:k}=e,...`), so
/// the override may be assigned, and the locale info is the query's data.
fn translations_context(c: &Captures<'_>, window: &str, at: usize) -> bool {
    let head = &window[at.saturating_sub(700)..at];
    let props = Regex::new(&format!(
        r"let [^;]*\{{children:{ID},localeOverride:{},initialMessages:{ID}\}}={ID},[^;]*\{{data:{}\}}={CALLEE}\({ID}\.{ID}\),\z",
        regex::escape(&c["ovr"]),
        regex::escape(&c["info"]),
    ))
    .expect("valid");
    props.is_match(head)
}

static IMPORT_CALL: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|[^A-Za-z0-9_$.])import\s*\("));

/// Every identifier `x` in `text` written as `x<suffix>` equals `want`.
fn all_same(text: &str, suffix: &str, want: &str) -> bool {
    let pattern = Regex::new(&format!(r"({ID}){}", regex::escape(suffix))).expect("valid");
    let mut any = false;
    for c in pattern.captures_iter(text) {
        any = true;
        if &c[1] != want {
            return false;
        }
    }
    any
}

/// Every identifier `x` in `text` written as `<prefix>x` equals `want`.
fn all_same_after(text: &str, prefix: &str, want: &str) -> bool {
    let pattern = Regex::new(&format!(r"{}({ID})", regex::escape(prefix))).expect("valid");
    let mut any = false;
    for c in pattern.captures_iter(text) {
        any = true;
        if &c[1] != want {
            return false;
        }
    }
    any
}

/// `name` is bound (declared or a parameter) shortly before `at`.
fn declared_before(window: &str, at: usize, name: &str) -> bool {
    let head = &window[at.saturating_sub(800)..at];
    let escaped = regex::escape(name);
    Regex::new(&format!(
        r"(?:\blet |\bconst |\bvar |[,(]){escaped}(?:=|,|\))"
    ))
    .expect("valid")
    .is_match(head)
}

/// The atom `query` read by the settings row is the predictions' availability
/// query, defined shortly before `at`: `query=(0,x.y)(...)` whose body starts
/// with the `cumberbatch-availability` key and asks the app's prediction
/// service (`isEnabledByRemoteConfig`).
fn availability_query_before(window: &str, at: usize, query: &str) -> bool {
    let head = &window[..at];
    let definition =
        Regex::new(&format!(r"[,;{{]{}={CALLEE}\(", regex::escape(query))).expect("valid");
    let Some(def) = definition.find_iter(head).last() else {
        return false;
    };
    let body = &head[def.start()..];
    body.find("queryKey:[\"cumberbatch-availability\",")
        .is_some_and(|key| key < 300)
        && body.contains(".isEnabledByRemoteConfig()")
}

fn distinct(names: &[&str]) -> bool {
    let set: std::collections::BTreeSet<&str> = names.iter().copied().collect();
    set.len() == names.len()
}

static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    vec![
        Rule {
            kind: GateKind::UiAccess,
            anchor: "\"personalAccessToken\"",
            before: 400,
            after: 1200,
            regex: &UI_ACCESS,
            accept: |c, window, at| {
                all_same(&c["gate"], "?.authMethod", &c["p"])
                    && c["p"] == c["p2"]
                    && c["m"] == c["m2"]
                    && distinct(&[&c["p"], &c["m"], &c["h"]])
                    && declared_before(window, at, &c["h"])
                    && window[at..].contains("serviceTierAccess:")
            },
            replace: |c, _, _| {
                Some(format!(
                    "({}||{})",
                    &c["gate"],
                    allow(&c["h"], &format!("{}?.authMethod", &c["p"]))
                ))
            },
        },
        Rule {
            kind: GateKind::UiAccess,
            anchor: "serviceTierAccess:",
            before: 2500,
            after: 0,
            regex: &UI_ACCESS_MEMO,
            accept: |c, window, at| {
                let same = |k: &str, others: &[&str]| others.iter().all(|o| c[k] == c[*o]);
                same("h", &["h2", "h3"])
                    && same("v", &["v2", "v3"])
                    && same("y", &["y2", "y3", "y4"])
                    && same("l", &["l2", "l3", "l4"])
                    && same("c", &["c2", "c3", "c4"])
                    && same("slot", &["slot2"])
                    && same("m", &["m2"])
                    && distinct(&[
                        &c["h"],
                        &c["v"],
                        &c["y"],
                        &c["l"],
                        &c["e"],
                        &c["m"],
                        &c["check"],
                    ])
                    && ui_access_check_before(window, at, &c["check"])
                    && window[at..].contains("serviceTierAccess:")
            },
            replace: |c, _, _| {
                Some(format!(
                    "{}=({}||{})",
                    &c["e"],
                    &c["l"],
                    allow(&c["h"], &c["y"])
                ))
            },
        },
        Rule {
            kind: GateKind::ModelSpeed,
            anchor: MODEL_SPEED_ANCHOR,
            before: 600,
            after: 80,
            regex: &MODEL_SPEED,
            accept: |c, window, at| {
                c["a"] == c["a2"]
                    && distinct(&[&c["a"], &c["h"]])
                    && declared_before(window, at, &c["h"])
            },
            replace: |c, _, _| {
                Some(format!(
                    "({}||{})",
                    &c["gate"],
                    allow(&c["h"], &format!("{}.authMethod", &c["a"]))
                ))
            },
        },
        Rule {
            kind: GateKind::Requirements,
            anchor: "\"personalAccessToken\"!==",
            before: 300,
            after: 500,
            regex: &REQUIREMENTS,
            accept: |c, _, _| {
                all_same_after(&c["gate"], "!==", &c["a"])
                    && c["a"] == c["a2"]
                    && c["h"] == c["h2"]
                    && distinct(&[&c["s"], &c["h"], &c["a"]])
            },
            replace: |c, _, _| Some(format!("{}&&!({})", &c["gate"], allow(&c["h"], &c["a"]))),
        },
        Rule {
            kind: GateKind::QueueDefault,
            anchor: "},async writeServiceTier(",
            before: 2400,
            after: 30,
            regex: &QUEUE_DEFAULT,
            accept: |c, window, at| {
                all_same(&c["gate"], ".account?.type", &c["r"])
                    && c["mgr"] == c["mgr2"]
                    && c.name("provider_mgr")
                        .is_none_or(|m| m.as_str() == &c["mgr"])
                    && distinct(&[&c["mgr"], &c["rt"], &c["r"]])
                    && window[..at].contains("async readServiceTier(")
            },
            replace: |c, _, _| {
                Some(format!(
                    "{}||{}",
                    &c["gate"],
                    allow(
                        &format!("{}.getHostId()", &c["mgr"]),
                        &format!("{}.account?.type", &c["r"])
                    )
                ))
            },
        },
        Rule {
            kind: GateKind::QueueExplicit,
            anchor: ".serviceTier:null",
            before: 3600,
            after: 20,
            regex: &QUEUE_EXPLICIT,
            accept: |c, window, at| {
                all_same(&c["gate"], "?.type", &c["acc"])
                    && c["o"] == c["o2"]
                    && explicit_context(c, window, at).is_some()
            },
            replace: |c, window, at| {
                let (host, runtime) = explicit_context(c, window, at)?;
                let (mgr, acc) = (&c["mgr"], &c["acc"]);
                // A queued turn can override executionHostId. Only use the
                // manager's API-key account for its own execution host.
                Some(format!(
                    "({}||{host}==={mgr}.getHostId()&&{}&&typeof {runtime}.isUsingCopilotInference==\"function\"&&!(await {runtime}.isUsingCopilotInference()))",
                    &c["gate"],
                    allow(&host, &format!("{acc}?.type"))
                ))
            },
        },
        Rule {
            kind: GateKind::PredictionSettings,
            anchor: PREDICTION_GATE_ARG,
            before: 20,
            after: 1500,
            regex: &PREDICTION_SETTINGS,
            accept: |_, window, at| {
                let rest = &window[at..];
                rest.contains("\"cumberbatch-availability\"")
                    && rest.contains(".isEnabledByRemoteConfig()")
            },
            replace: |c, _, _| Some(format!("({}||{})", &c["gate"], force_gate())),
        },
        Rule {
            kind: GateKind::PredictionSettings,
            anchor: PREDICTION_GATE_ARG,
            before: 1500,
            after: 200,
            regex: &PREDICTION_SETTINGS_ATOM,
            accept: |c, window, at| {
                c["g"] == c["g2"]
                    && c["g"] == c["g3"]
                    && c["d"] == c["d2"]
                    && c["e"] == c["e2"]
                    && distinct(&[&c["g"], &c["d"], &c["e"], &c["q"]])
                    && availability_query_before(window, at, &c["q"])
            },
            replace: |c, _, _| Some(format!("({}||{})", &c["gate"], force_gate())),
        },
        Rule {
            kind: GateKind::PredictionLive,
            anchor: PREDICTION_GATE_ARG,
            before: 900,
            after: 3000,
            regex: &PREDICTION_LIVE,
            accept: |_, window, at| {
                let (head, rest) = window.split_at(at);
                head.contains(".appServices?.cumberbatch")
                    && rest.contains(".requestUserMessagePrediction(")
                    && rest.contains("generationTrigger:\"live\"")
            },
            replace: |c, _, _| Some(format!("({}||{})", &c["gate"], force_gate())),
        },
        Rule {
            kind: GateKind::PredictionComposer,
            anchor: PREDICTION_GATE_ARG,
            before: 80,
            after: 160,
            regex: &PREDICTION_COMPOSER,
            accept: |c, _, _| c["g"] == c["g2"] && c["g"] == c["g3"],
            replace: |c, _, _| Some(format!("({}||{})", &c["gate"], force_gate())),
        },
        Rule {
            kind: GateKind::PredictionServices,
            anchor: SERVICES_ANCHOR,
            before: 200,
            after: 200,
            regex: &PREDICTION_SERVICES,
            accept: |c, window, at| {
                let m = &c["m"];
                m == &c["m2"]
                    && m == &c["m3"]
                    && declared_before(window, at, m)
                    && window[..at].contains("async function")
                    && window[at..].contains(&format!("{m}.appServices."))
            },
            replace: |c, _, _| {
                Some(format!(
                    "(s=>globalThis.__superbaSpeedMenu?.services?.(s)??s)({})",
                    &c["gate"]
                ))
            },
        },
        Rule {
            kind: GateKind::PredictionServices,
            anchor: SERVICES_HOST_ANCHOR,
            before: 1200,
            after: 120,
            regex: &PREDICTION_SERVICES_HOST,
            accept: |c, window, at| {
                let m = &c["m"];
                m == &c["m2"]
                    && c["t"] == c["t2"]
                    && c["t"] == c["t3"]
                    && distinct(&[m, &c["t"]])
                    && declared_before(window, at, m)
            },
            replace: |c, _, _| {
                Some(format!(
                    "(s=>globalThis.__superbaSpeedMenu?.services?.(s)??s)({})",
                    &c["gate"]
                ))
            },
        },
        Rule {
            kind: GateKind::PredictionClient,
            anchor: CLIENT_ANCHOR,
            before: 900,
            after: 40,
            regex: &PREDICTION_CLIENT,
            accept: |c, window, at| {
                ["h", "d", "u", "r", "i"]
                    .iter()
                    .all(|k| c[*k] == c[format!("{k}2").as_str()])
                    && client_extra_fields(c)
                    && window[..at].contains("sendConfigReadRequestMemoized=")
            },
            replace: |c, _, _| {
                Some(format!(
                    "{},globalThis.__superbaSpeedMenu?.client?.(this)",
                    &c["gate"]
                ))
            },
        },
        Rule {
            kind: GateKind::Language,
            anchor: TRANSLATIONS_ANCHOR,
            before: 800,
            after: 600,
            regex: &TRANSLATIONS,
            accept: |c, window, at| {
                let same = |k: &str, others: &[&str]| others.iter().all(|o| c[k] == c[*o]);
                same("layer", &["layer2", "layer3", "layer4", "layer5"])
                    && same("memo", &["memo2", "memo3", "memo4"])
                    && same("t", &["t2", "t3", "t4"])
                    && same("info", &["info2"])
                    && same("ovr", &["ovr2", "ovr3"])
                    && same("label", &["label2"])
                    && distinct(&[
                        &c["layer"],
                        &c["memo"],
                        &c["t"],
                        &c["on"],
                        &c["src"],
                        &c["ide"],
                        &c["sys"],
                        &c["eng"],
                        &c["ovr"],
                        &c["n"],
                        &c["info"],
                    ])
                    && translations_context(c, window, at)
            },
            replace: |c, window, _| {
                let (gate, flag, ovr) = (c.name("gate")?, c.name("flag")?, c.name("ovr")?);
                let o = ovr.as_str();
                Some(format!(
                    "({}||{FORCE_I18N}){}{o}={o}||({CHOSEN_LOCALE}??{o}){}",
                    flag.as_str(),
                    &window[flag.end()..ovr.start()],
                    &window[ovr.end()..gate.end()],
                ))
            },
        },
        Rule {
            kind: GateKind::StatsigClient,
            anchor: STATSIG_ANCHOR,
            before: 40_000,
            after: 40,
            regex: &STATSIG_CLIENT,
            accept: |c, window, at| {
                let head = &window[..at];
                c["a"] == c["a2"]
                    && c["b"] == c["b2"]
                    && c["c"] == c["c2"]
                    && distinct(&[&c["a"], &c["b"], &c["c"]])
                    && (head.contains(".useStatsigInternalClientFactoryAsync)(")
                        || head.contains(".useStatsigInternalClientFactoryAsync("))
                    && head.contains(&format!("return {}(", &c["f"]))
            },
            replace: |c, _, _| {
                Some(format!(
                    "(s=>globalThis.__superbaSpeedMenu?.statsig?.(s)??s)({})",
                    &c["gate"]
                ))
            },
        },
    ]
});

/// The execution host and runtime bindings of the explicit gate: `H =
/// options?.executionHostId ?? manager.getHostId()` and the `runtime` of the
/// enclosing queue function's options (`function(manager,{...runtime:R})`).
fn explicit_context(c: &Captures<'_>, window: &str, at: usize) -> Option<(String, String)> {
    let head = &window[..at];
    let (o, mgr, acc) = (&c["o"], &c["mgr"], &c["acc"]);
    let host_re = Regex::new(&format!(
        r"[,;{{(](?:let )?({ID})={}\?\.executionHostId\?\?{}\.getHostId\(\)",
        regex::escape(o),
        regex::escape(mgr)
    ))
    .ok()?;
    let host = host_re.captures_iter(head).last()?[1].to_owned();
    let header_re = Regex::new(&format!(
        r"function\({},\{{([^{{}}]{{0,200}})\}}",
        regex::escape(mgr)
    ))
    .ok()?;
    let fields = header_re.captures_iter(head).last()?[1].to_owned();
    let runtime = Regex::new(&format!(r"(?:^|,)runtime:({ID})(?:,|$)"))
        .ok()?
        .captures(&fields)?[1]
        .to_owned();
    if !head.contains(".submissionOptions") {
        return None;
    }
    distinct(&[o, mgr, acc, &host, &runtime]).then_some((host, runtime))
}

/// One gate found in a factory: byte range of the `gate` capture in the
/// factory source and its replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Hit {
    kind: GateKind,
    start: usize,
    end: usize,
    text: String,
}

fn char_floor(s: &str, mut i: usize) -> usize {
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Gates in one factory source.
fn factory_hits(source: &str) -> Vec<Hit> {
    let mut hits: Vec<Hit> = Vec::new();
    for rule in RULES.iter() {
        for (pos, _) in source.match_indices(rule.anchor) {
            let from = char_floor(source, pos.saturating_sub(rule.before));
            let to = char_floor(
                source,
                (pos + rule.anchor.len() + rule.after).min(source.len()),
            );
            let window = &source[from..to];
            for c in rule.regex.captures_iter(window) {
                let whole = c.get(0).expect("match");
                if !(rule.accept)(&c, window, whole.start()) {
                    continue;
                }
                let Some(text) = (rule.replace)(&c, window, whole.start()) else {
                    continue;
                };
                let gate = c.name("gate").expect("gate capture");
                let hit = Hit {
                    kind: rule.kind,
                    start: from + gate.start(),
                    end: from + gate.end(),
                    text,
                };
                if !hits.contains(&hit) {
                    hits.push(hit);
                }
            }
        }
    }
    hits
}

/// Apply `hits` to `source` (they must not overlap).
fn apply(source: &str, hits: &[Hit]) -> Option<String> {
    let mut sorted: Vec<&Hit> = hits.iter().collect();
    sorted.sort_by_key(|h| h.start);
    let mut out = String::with_capacity(source.len() + 512);
    let mut at = 0;
    for h in sorted {
        if h.start < at || h.text.contains(['\n', '\r']) {
            return None;
        }
        out.push_str(&source[at..h.start]);
        out.push_str(&h.text);
        at = h.end;
    }
    out.push_str(&source[at..]);
    Some(out)
}

/// The plan for a set of chunk texts (path, text).
///
/// A module that ships in several chunks is minified separately in each (its
/// local names differ), so each distinct source is a variant with its own
/// patched copy. Every variant of a module must hold the same gates, and each
/// gate must be in exactly one module, which no entry chunk's own table holds
/// (the runtime reads that table without assigning it, so a copy there would
/// run unpatched). The speed-menu gates go together (one
/// problem drops all four); each prediction check stands on its own. A module
/// holding gates of both sets is not used for the predictions. There is no
/// plan when nothing at all can be patched. Any chunk may show the language
/// query of [`Plan::durable_languages_loop`] (it is read, not patched).
pub fn plan_from_chunks<'a>(
    chunks: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> std::result::Result<Plan, NoPlan> {
    let no = |reason: String| NoPlan {
        version: PLAN_VERSION,
        reason,
    };
    // id -> variants (factory, hits), distinct sources only.
    let mut found: BTreeMap<String, Vec<(Factory<'a>, Vec<Hit>)>> = BTreeMap::new();
    let mut durable_languages_loop = false;
    let mut feature_gates: Vec<&str> = Vec::new();
    for (path, text) in chunks {
        for (id, _) in FEATURE_GATES {
            if !feature_gates.contains(id) && text.contains(&format!("\"{id}\")")) {
                feature_gates.push(id);
            }
        }
        if !CHUNK_ANCHORS.iter().any(|a| text.contains(a)) {
            continue;
        }
        durable_languages_loop |= has_languages_loop(text);
        let Some(factories) = chunk_factories(text) else {
            // A chunk that holds a gate but cannot be split is a plan failure;
            // others (shaped differently, no gate) do not matter.
            if RULES.iter().any(|r| text.contains(r.anchor)) && text.contains("__webpack_modules__")
            {
                return Err(no(format!("cannot split {path}")));
            }
            continue;
        };
        for f in factories {
            if !CHUNK_ANCHORS.iter().any(|a| f.source.contains(a)) {
                continue;
            }
            let variants = found.entry(f.id()).or_default();
            if let Some((original, _)) = variants
                .iter_mut()
                .find(|(original, _)| original.source == f.source)
            {
                // The same copy in an entry chunk is not swapped there either.
                original.entry |= f.entry;
                continue;
            }
            let hits = factory_hits(f.source);
            variants.push((f, hits));
        }
    }
    // Modules without any gate in any copy are not ours.
    found.retain(|_, variants| variants.iter().any(|(_, hits)| !hits.is_empty()));
    // The first problem of each gate, and the modules holding it.
    let mut problems: BTreeMap<GateKind, String> = BTreeMap::new();
    let mut modules_of: BTreeMap<GateKind, Vec<String>> = BTreeMap::new();
    for (id, variants) in &found {
        let kinds = |hits: &[Hit]| {
            let mut k: Vec<GateKind> = hits.iter().map(|h| h.kind).collect();
            k.sort();
            k
        };
        let mut all: Vec<GateKind> = variants.iter().flat_map(|(_, hits)| kinds(hits)).collect();
        all.sort();
        all.dedup();
        let mut fail = |kinds: &[GateKind], why: String| {
            for k in kinds {
                problems.entry(*k).or_insert_with(|| why.clone());
            }
        };
        if variants.iter().any(|(original, _)| original.entry) {
            // The runtime reads an entry chunk's own table without assigning
            // it, so this copy would run unpatched.
            fail(&all, format!("module {id} is in an entry chunk"));
            continue;
        }
        let first = kinds(&variants[0].1);
        if variants.iter().any(|(_, hits)| kinds(hits) != first) {
            fail(&all, format!("module {id}: copies differ in gates"));
            continue;
        }
        let uses_import = variants.iter().any(|(original, _)| {
            original.source.contains("import.meta") || IMPORT_CALL.is_match(original.source)
        });
        if uses_import {
            // The copies are compiled in a classic script at the document's
            // URL: module syntax or relative imports would break or resolve
            // elsewhere.
            fail(&all, format!("module {id} uses import"));
            continue;
        }
        let mixed = all.iter().any(|k| k.set() == PatchSet::SpeedMenu)
            && all.iter().any(|k| k.set() == PatchSet::Predictions);
        for kind in &all {
            let n = first.iter().filter(|k| *k == kind).count();
            if n != kind.hits_per_module() {
                fail(
                    &[*kind],
                    format!("module {id}: {} matches {n} times", kind.name()),
                );
            } else if mixed && kind.set() == PatchSet::Predictions {
                fail(
                    &[*kind],
                    format!("module {id}: {} shares it with the speed menu", kind.name()),
                );
            } else {
                modules_of.entry(*kind).or_default().push(id.clone());
            }
        }
    }
    for kind in GateKind::ALL {
        let n = modules_of.get(&kind).map_or(0, Vec::len);
        if n != 1 && !problems.contains_key(&kind) {
            problems.insert(kind, format!("{}: {n} matches", kind.name()));
        }
    }
    let pairs = GateKind::PAIRED
        .into_iter()
        .flat_map(|(a, b)| [(a, b), (b, a)])
        .chain(GateKind::NEEDS.into_iter().map(|(a, b)| (b, a)));
    for (x, y) in pairs {
        if problems.contains_key(&x) && !problems.contains_key(&y) {
            problems.insert(y, format!("{}: needs {}", y.name(), x.name()));
        }
    }
    let joined = |kinds: &[GateKind]| {
        let mut reasons: Vec<&str> = Vec::new();
        for k in kinds {
            if let Some(r) = problems.get(k)
                && !reasons.contains(&r.as_str())
            {
                reasons.push(r);
            }
        }
        reasons.join(", ")
    };
    // The gates that get patched.
    let mut patched: Vec<GateKind> = Vec::new();
    let mut skipped: BTreeMap<PatchSet, String> = BTreeMap::new();
    let speed = joined(&GateKind::SPEED_MENU);
    if speed.is_empty() {
        patched.extend(GateKind::SPEED_MENU);
        // The speed remembered per model (app 26.1212 and later) goes with
        // the menu where the build has it, in one module.
        if !problems.contains_key(&GateKind::ModelSpeed) {
            patched.push(GateKind::ModelSpeed);
        }
    } else {
        skipped.insert(PatchSet::SpeedMenu, speed);
    }
    let predictions = joined(&GateKind::PREDICTIONS);
    patched.extend(
        GateKind::PREDICTIONS
            .into_iter()
            .chain([GateKind::Language, GateKind::StatsigClient])
            .filter(|k| !problems.contains_key(k)),
    );
    if !predictions.is_empty() {
        skipped.insert(PatchSet::Predictions, predictions);
    }
    let language = joined(&[GateKind::Language]);
    if !language.is_empty() {
        skipped.insert(PatchSet::Language, language);
    }
    let mut features = joined(&[GateKind::StatsigClient]);
    if features.is_empty() && feature_gates.is_empty() {
        features = "feature gates: 0 matches".to_owned();
    }
    if !features.is_empty() {
        skipped.insert(PatchSet::Features, features);
    }
    let mut modules = Vec::new();
    for (id, variants) in found {
        for (factory, hits) in variants {
            let hits: Vec<Hit> = hits
                .into_iter()
                .filter(|h| patched.contains(&h.kind))
                .collect();
            if hits.is_empty() {
                continue;
            }
            let patched = apply(factory.source, &hits)
                .ok_or_else(|| no(format!("overlapping gates in {id}")))?;
            let mut gates: Vec<GateKind> = hits.iter().map(|h| h.kind).collect();
            gates.sort();
            gates.dedup();
            modules.push(PatchedModule {
                key: factory.key.to_owned(),
                id: id.clone(),
                original_len: factory.source.encode_utf16().count(),
                original_fnv: fnv1a_utf16(factory.source),
                source: factory.patched_property(patched),
                gates,
            });
        }
    }
    if modules.is_empty() {
        return Err(no(skipped.into_values().collect::<Vec<_>>().join(", ")));
    }
    Ok(Plan {
        version: PLAN_VERSION,
        modules,
        skipped,
        durable_languages_loop,
        feature_gates: FEATURE_GATES
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| feature_gates.contains(id))
            .map(str::to_owned)
            .collect(),
    })
}

/// The plan for the renderer bundle in `asar` (blocking: reads every chunk
/// that may hold a gate, ~0.5-1 s for a 760 MB archive from the page cache).
pub fn plan_for_asar(asar: &Path) -> superba_core::Result<std::result::Result<Plan, NoPlan>> {
    let mut archive = Archive::open(asar)?;
    let entries: Vec<_> = archive
        .entries()
        .iter()
        .filter(|e| {
            e.path.starts_with("webview/assets/")
                && e.path.ends_with(".js")
                && e.size <= CHUNK_LIMIT
        })
        .cloned()
        .collect();
    let gate_args: Vec<String> = FEATURE_GATES
        .iter()
        .map(|(id, _)| format!("\"{id}\")"))
        .collect();
    let finders: Vec<memchr::memmem::Finder<'_>> = CHUNK_ANCHORS
        .iter()
        .copied()
        .chain(gate_args.iter().map(String::as_str))
        .map(|a| memchr::memmem::Finder::new(a.as_bytes()))
        .collect();
    let mut buf = Vec::new();
    let mut chunks: Vec<(String, String)> = Vec::new();
    for entry in entries {
        archive
            .read_into(&entry, &mut buf)
            .map_err(|e| superba_core::Error::io(asar, &e))?;
        if !finders.iter().any(|f| f.find(&buf).is_some()) {
            continue;
        }
        if let Ok(text) = std::str::from_utf8(&buf) {
            chunks.push((entry.path.clone(), text.to_owned()));
        }
    }
    Ok(plan_from_chunks(
        chunks.iter().map(|(p, t)| (p.as_str(), t.as_str())),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic chunks shaped like the 26.1106 renderer (identifiers renamed).
    const UI: &str = r#"aB12(e,t,a){var n=a("Q1");a.d(t,{},{U:function(e){let t,a,c,d=(0,n.c)(10),u=(0,s.Ul)(i.Dc),hh=e?.hostId??u,pp=(0,o.tn)(hh),g=pp?.authMethod==="chatgpt"||pp?.authMethod==="personalAccessToken"||pp?.authMethod==="amazonBedrock",m=pp?.authMethod??null;d[0]!==hh||d[1]!==m?(t={authMethod:m,hostId:hh},d[0]=hh,d[1]=m,d[2]=t):t=d[2];let{data:f,isPending:x}=(0,s._U)(l.b9,t),y=!!pp?.isLoading||g&&x;return{serviceTierAccess:g&&!y&&null!=f?f:null,isLoading:y}}})}"#;
    const REQ: &str = r#"cD34(e,t,n){n.d(t,{},{e:async function(e,t,n,u){try{let m=await async function(q,w){let z=await (0,l.s)(q,w);if("chatgpt"!==z&&"personalAccessToken"!==z&&"amazonBedrock"!==z)return null;let i=await (0,o.Wr)(q,w,{priority:"critical"});return q.query.setData(o.b9,{authMethod:z,hostId:w},i),(0,r.W6)(i)}(e,t);return m}catch(e){return null}}})}"#;
    const QUEUE: &str = r#"eF56(e,t,n){this.x=function(e,{runtime:t},n,r){let i=null;return{async readServiceTier(r){for(;null!=i;)await i.catch(()=>void 0);return n(),f(e.requestClient,e.logger,r,async()=>{if("local"===e.getHostId()&&await t.isUsingCopilotInference())return!1;let k=await e.getAccount({priority:"critical"});return k.account?.type==="chatgpt"||k.account?.type==="amazonBedrock"})},async writeServiceTier(t,a){return 1}}},this.y={prepare:function(e,{settings:t,storage:n,filesystem:r,runtime:i},a,s,o){return async(l,u)=>{let d=u.submissionOptions,c=u.context.workPermissions,h=d?.executionHostId??e.getHostId();let[E,I]=await Promise.all([(async()=>{if(null==d)return a(null);if(null==d.serviceTier)return null;let{account:z}=await e.getAccount({priority:"critical"});return z?.type==="chatgpt"||z?.type==="amazonBedrock"?d.serviceTier:null})(),1]);return E}}}}"#;

    /// The reasons of a bundle without any prediction check, messages
    /// provider or Statsig client.
    const NO_PREDICTIONS: &str = "prediction_settings: 0 matches, prediction_live: 0 matches, \
         prediction_composer: 0 matches, prediction_services: 0 matches, prediction_client: 0 matches, \
         language: 0 matches, statsig_client: 0 matches";

    fn chunk(modules: &[&str]) -> String {
        format!(
            "export const __rspack_esm_ids=[1];export const __webpack_modules__={{{}}};\n//# sourceMappingURL=1.js.map",
            modules.join(",")
        )
    }

    #[test]
    fn splits_chunk_factories() {
        let text = chunk(&[
            "aa(e,t){t.x=\"}\"}",
            "\"b-1\"(e){/}/.test(e)}",
            "cd:(function(e){return /[(){}]/.test(e)})",
            "12(e,t,n){}",
        ]);
        let f = chunk_factories(&text).unwrap();
        assert_eq!(
            f.iter().map(|f| (f.key, f.source)).collect::<Vec<_>>(),
            [
                ("aa", "aa(e,t){t.x=\"}\"}"),
                ("\"b-1\"", "\"b-1\"(e){/}/.test(e)}"),
                ("cd", "function(e){return /[(){}]/.test(e)}"),
                ("12", "12(e,t,n){}")
            ]
        );
        assert_eq!(f[1].id(), "b-1");
    }

    #[test]
    fn finds_and_patches_all_four_gates() {
        let one = chunk(&[UI, REQ]);
        let two = chunk(&[QUEUE, "zz(e){}"]);
        // The UI module ships in a second chunk too.
        let three = chunk(&[UI]);
        let plan = plan_from_chunks([
            ("a.js", one.as_str()),
            ("b.js", two.as_str()),
            ("c.js", three.as_str()),
        ])
        .unwrap();
        let by_id: BTreeMap<_, _> = plan.modules.iter().map(|m| (m.id.as_str(), m)).collect();
        assert_eq!(
            by_id.keys().copied().collect::<Vec<_>>(),
            ["aB12", "cD34", "eF56"]
        );
        assert_eq!(
            by_id["eF56"].gates,
            [GateKind::QueueDefault, GateKind::QueueExplicit]
        );
        let ui = &by_id["aB12"].source;
        assert!(ui.contains(r#"g=(pp?.authMethod==="chatgpt"||pp?.authMethod==="personalAccessToken"||pp?.authMethod==="amazonBedrock"||globalThis.__superbaSpeedMenu?.allow?.(hh,pp?.authMethod)===!0),m="#), "{ui}");
        let req = &by_id["cD34"].source;
        assert!(req.contains(r#"if("chatgpt"!==z&&"personalAccessToken"!==z&&"amazonBedrock"!==z&&!(globalThis.__superbaSpeedMenu?.allow?.(w,z)===!0))return null;"#), "{req}");
        let q = &by_id["eF56"].source;
        assert!(q.contains(r#"return k.account?.type==="chatgpt"||k.account?.type==="amazonBedrock"||globalThis.__superbaSpeedMenu?.allow?.(e.getHostId(),k.account?.type)===!0})},async writeServiceTier("#), "{q}");
        assert!(q.contains(r#"return (z?.type==="chatgpt"||z?.type==="amazonBedrock"||h===e.getHostId()&&globalThis.__superbaSpeedMenu?.allow?.(h,z?.type)===!0&&typeof i.isUsingCopilotInference=="function"&&!(await i.isUsingCopilotInference()))?d.serviceTier:null"#), "{q}");
        assert_eq!(by_id["aB12"].original_len, UI.encode_utf16().count());
        assert_eq!(by_id["aB12"].original_fnv, fnv1a_utf16(UI));
    }

    #[test]
    fn patches_queue_with_model_provider_argument() {
        let queue = QUEUE[4..].replace(
            "})},async writeServiceTier",
            "},e.getThreadModelProvider(r))},async writeServiceTier",
        );
        let text = chunk(&[UI, REQ, &format!("eF56:(function{queue})")]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        let module = plan.modules.iter().find(|m| m.id == "eF56").unwrap();
        assert_eq!(
            module.gates,
            [GateKind::QueueDefault, GateKind::QueueExplicit]
        );
        assert!(module.source.contains(
            "allow?.(e.getHostId(),k.account?.type)===!0},e.getThreadModelProvider(r))},async writeServiceTier"
        ));
    }

    // The queue module of app 26.1120 (`Q4vP`, parenthesized factory), cut
    // down to the two queue gates: `readServiceTier` inlines its helper, which
    // reads `model/list` for the thread's model provider, the extra argument
    // `getThreadModelProvider(r)` passes.
    const QUEUE_1120: &str = r#"Q4vP:(function(e,t,n){this.x=function(e,{runtime:t},n,r){let i=null;return{async readServiceTier(r){for(;null!=i;)await i.catch(()=>void 0);return n(),async function(e,t,n,r,i){try{if(!await r())return null;let{data:l}=await e.sendRequest("model/list",{modelProvider:i,includeHidden:!0,cursor:null,limit:100},{priority:"critical"});return l.find(e=>e.model===n)??null}catch(e){return t.error("Failed to read saved service tier for request",{safe:{},sensitive:{error:e}}),null}}(e.requestClient,e.logger,e.getConversation(r)?.latestModel||null,async()=>{if("local"===e.getHostId()&&await t.isUsingCopilotInference())return!1;let n=await e.getAccount({priority:"critical"});return n.account?.type==="chatgpt"||n.account?.type==="amazonBedrock"},e.getThreadModelProvider(r))},async writeServiceTier(t,a){return 1}}},this.y={prepare:function(e,{settings:t,storage:n,filesystem:r,runtime:i},a,s,o){return async(l,u)=>{let d=u.submissionOptions,c=u.context.workPermissions,p=null!=c,h=d?.executionHostId??e.getHostId();let[I,E]=await Promise.all([(async()=>{if(null==d)return a(l);if(null==d.serviceTier)return null;let{account:t}=await e.getAccount({priority:"critical"});return t?.type==="chatgpt"||t?.type==="amazonBedrock"?d.serviceTier:null})(),1]);return I}}}})"#;

    /// `module` (method form, `id(e,t,n){...}`) as a parenthesized factory
    /// (`id:(function(e,t,n){...})`), and the function source in it.
    fn parenthesized(module: &str) -> (String, String) {
        let params = module.find('(').unwrap();
        let function = format!("function{}", &module[params..]);
        (format!("{}:({function})", &module[..params]), function)
    }

    #[test]
    fn splits_parenthesized_factories_with_any_key() {
        // A chunk of app 26.1120 holds one form only; both together work too.
        let text = chunk(&[
            "DrOk:(function(e,t){t.A={Dialog:\"Dialog-IruUQy\"}})",
            "12:(function(e,t,n){n.d(t,{x:()=>\")}\"})})",
            "\"a-b\":(function(e){return`})${e}`})",
            "$q_1(e){}",
        ]);
        let f = chunk_factories(&text).unwrap();
        assert_eq!(
            f.iter()
                .map(|f| (f.id(), f.key, f.source))
                .collect::<Vec<_>>(),
            [
                (
                    "DrOk".to_owned(),
                    "DrOk",
                    "function(e,t){t.A={Dialog:\"Dialog-IruUQy\"}}"
                ),
                (
                    "12".to_owned(),
                    "12",
                    "function(e,t,n){n.d(t,{x:()=>\")}\"})}"
                ),
                ("a-b".to_owned(), "\"a-b\"", "function(e){return`})${e}`}"),
                ("$q_1".to_owned(), "$q_1", "$q_1(e){}"),
            ]
        );
    }

    #[test]
    fn other_factory_shapes_are_not_split() {
        // Forms no app build uses: refused rather than guessed, so a chunk with
        // a gate in it gives no plan and the app runs unchanged.
        for odd in [
            "aa:(function(e){}",
            "aa:(function(e){}))",
            "aa:(function e(t){})",
            "aa:(function (e){})",
            "aa:(function*(e){})",
            "aa:(async function(e){})",
            "aa:((e,t)=>{})",
            "aa:function(e){}",
            "aa: (function(e){})",
        ] {
            let text = chunk(&["bb(e){}", odd]);
            assert_eq!(chunk_factories(&text), None, "{odd}");
        }
        let (ui, _) = parenthesized(UI);
        let broken = chunk(&[&ui[..ui.len() - 1], REQ, QUEUE]);
        assert_eq!(
            plan_from_chunks([("webview/assets/async/1.js", broken.as_str())])
                .unwrap_err()
                .reason,
            "cannot split webview/assets/async/1.js"
        );
    }

    #[test]
    fn plans_the_1120_shapes() {
        // ipV4 and most PAzX copies stay methods in 26.1120; the queue module
        // and one requirements copy are parenthesized.
        let (req, req_function) = parenthesized(&REQ.replace("cD34", "PAzX"));
        let ui = UI.replace("aB12", "ipV4");
        let a = chunk(&[&ui]);
        let b = chunk(&[&req, QUEUE_1120]);
        let plan = plan_from_chunks([("a.js", a.as_str()), ("b.js", b.as_str())]).unwrap();
        let m = by_id(&plan);
        assert_eq!(
            m.keys().copied().collect::<Vec<_>>(),
            ["PAzX", "Q4vP", "ipV4"]
        );
        assert_eq!(
            m["Q4vP"].gates,
            [GateKind::QueueDefault, GateKind::QueueExplicit]
        );
        // The fingerprint is what `toString` gives in the page: the function,
        // without the key and the parentheses; the method keeps its key.
        let queue_function = &QUEUE_1120["Q4vP:(".len()..QUEUE_1120.len() - 1];
        assert!(queue_function.starts_with("function(e,t,n){") && queue_function.ends_with("}}}}"));
        assert_eq!(
            m["Q4vP"].original_len,
            queue_function.encode_utf16().count()
        );
        assert_eq!(m["Q4vP"].original_fnv, fnv1a_utf16(queue_function));
        assert_eq!(m["PAzX"].original_fnv, fnv1a_utf16(&req_function));
        assert_eq!(m["ipV4"].original_fnv, fnv1a_utf16(&ui));
        // The copy goes back in its own form.
        let q = &m["Q4vP"].source;
        assert!(
            q.starts_with("Q4vP:(function(e,t,n){") && q.ends_with("}}}})"),
            "{q}"
        );
        assert!(m["PAzX"].source.starts_with("PAzX:(function(e,t,n){"));
        assert!(m["ipV4"].source.starts_with("ipV4(e,t,a){"));
        assert!(q.contains(r#"return n.account?.type==="chatgpt"||n.account?.type==="amazonBedrock"||globalThis.__superbaSpeedMenu?.allow?.(e.getHostId(),n.account?.type)===!0},e.getThreadModelProvider(r))},async writeServiceTier("#), "{q}");
        assert!(q.contains(r#"return (t?.type==="chatgpt"||t?.type==="amazonBedrock"||h===e.getHostId()&&globalThis.__superbaSpeedMenu?.allow?.(h,t?.type)===!0&&typeof i.isUsingCopilotInference=="function"&&!(await i.isUsingCopilotInference()))?d.serviceTier:null"#), "{q}");
        // Apart from the gates the copy is the original property.
        let unpatched = q
            .replace("||globalThis.__superbaSpeedMenu?.allow?.(e.getHostId(),n.account?.type)===!0", "")
            .replace("(t?.type===\"chatgpt\"||t?.type===\"amazonBedrock\"||h===e.getHostId()&&globalThis.__superbaSpeedMenu?.allow?.(h,t?.type)===!0&&typeof i.isUsingCopilotInference==\"function\"&&!(await i.isUsingCopilotInference()))", "t?.type===\"chatgpt\"||t?.type===\"amazonBedrock\"");
        assert_eq!(unpatched, QUEUE_1120);
        // The document script gets it as a property of its variant's object.
        let script = super::super::document_script(&plan, PatchSets::default());
        assert!(
            script.contains("{Q4vP:(function(e,t,n){this.x="),
            "{script}"
        );
    }

    #[test]
    fn the_model_provider_of_another_manager_is_refused() {
        let other = QUEUE_1120.replace(
            "},e.getThreadModelProvider(r))",
            "},o.getThreadModelProvider(r))",
        );
        let text = chunk(&[UI, REQ, &other]);
        let err = plan_from_chunks([("a.js", text.as_str())]).unwrap_err();
        assert_eq!(
            err.reason,
            format!("queue_default: 0 matches, {NO_PREDICTIONS}")
        );
        // Another call in its place is not the provider argument either.
        let other = QUEUE_1120.replace("},e.getThreadModelProvider(r))", "},e.getThreadModel(r))");
        let text = chunk(&[UI, REQ, &other]);
        let err = plan_from_chunks([("a.js", text.as_str())]).unwrap_err();
        assert_eq!(
            err.reason,
            format!("queue_default: 0 matches, {NO_PREDICTIONS}")
        );
    }

    #[test]
    fn missing_or_duplicate_gates_give_no_plan() {
        let partial = chunk(&[UI, REQ]);
        let err = plan_from_chunks([("a.js", partial.as_str())]).unwrap_err();
        assert_eq!(
            err.reason,
            format!("queue_default: 0 matches, queue_explicit: 0 matches, {NO_PREDICTIONS}")
        );
        // The same gate in two different modules.
        let other_ui = UI.replacen("aB12", "zZ99", 1);
        let twice = chunk(&[UI, &other_ui, REQ, QUEUE]);
        let err = plan_from_chunks([("a.js", twice.as_str())]).unwrap_err();
        assert_eq!(
            err.reason,
            format!("ui_access: 2 matches, {NO_PREDICTIONS}")
        );
    }

    #[test]
    fn copies_minified_differently_are_variants() {
        let a = chunk(&[UI, REQ, QUEUE]);
        let renamed = format!("function{}", UI[4..].replace("hh", "kk"));
        let b = chunk(&[&format!("aB12:({renamed})")]);
        let plan = plan_from_chunks([("a.js", a.as_str()), ("b.js", b.as_str())]).unwrap();
        let ui: Vec<_> = plan.modules.iter().filter(|m| m.id == "aB12").collect();
        assert_eq!(ui.len(), 2);
        assert!(
            ui[1].source.contains("allow?.(kk,pp?.authMethod)"),
            "{}",
            ui[1].source
        );
        assert!(ui[1].source.starts_with("aB12:(function("));
        assert!(ui[1].source.ends_with("})"));
        assert_eq!(ui[1].original_len, renamed.encode_utf16().count());
        assert_eq!(ui[1].original_fnv, fnv1a_utf16(&renamed));
        assert_ne!(ui[0].original_fnv, ui[1].original_fnv);
        // A copy without the gate makes the module unusable.
        let broken = chunk(&[&UI.replace("\"personalAccessToken\"", "\"other\"")]);
        let err = plan_from_chunks([("a.js", a.as_str()), ("b.js", broken.as_str())]).unwrap_err();
        assert_eq!(
            err.reason,
            format!("module aB12: copies differ in gates, {NO_PREDICTIONS}")
        );
    }

    #[test]
    fn shadowed_or_undeclared_bindings_are_refused() {
        // The account binding shadows the execution host.
        let shadow = QUEUE.replace("let{account:z}", "let{account:h}").replace(
            "return z?.type===\"chatgpt\"||z?.type",
            "return h?.type===\"chatgpt\"||h?.type",
        );
        let text = chunk(&[UI, REQ, &shadow]);
        let err = plan_from_chunks([("a.js", text.as_str())]).unwrap_err();
        assert_eq!(
            err.reason,
            format!("queue_explicit: 0 matches, {NO_PREDICTIONS}")
        );
    }

    #[test]
    fn modules_using_import_are_refused() {
        let ui = UI.replace("var n=a(\"Q1\");", "var n=import(\"./x.js\");");
        let text = chunk(&[&ui, REQ, QUEUE]);
        let err = plan_from_chunks([("a.js", text.as_str())]).unwrap_err();
        assert_eq!(
            err.reason,
            format!("module aB12 uses import, {NO_PREDICTIONS}")
        );
    }

    // Excerpts of the three prediction checks in app 26.1106 (minified as
    // shipped, trimmed to the factory around them) and the cloud-task check
    // that stays as it is.
    const SETTINGS_1106: &str = r#"KM95(e,t,n){n.d(t,{},{$:function(){let e,t,a,c=(0,r.c)(17),u=(0,g.gh)(L.u);c[0]===Symbol.for("react.memo_cache_sentinel")?(e=(0,H.W)(),c[0]=e):e=c[0];let h=e.enabled,p=(0,F.iK)(h),m=(0,G.Zj)("4290031608"),f=Y.appServices.cumberbatch,y=(0,g.Ul)(q.chatGptAuthenticatedAccountId$),b=(0,g.Ul)(q.o8);c[1]!==y||c[2]!==b?(t=["cumberbatch-availability",y,b],c[1]=y,c[2]=b,c[3]=t):t=c[3],c[4]!==y||c[5]!==m||c[6]!==u||c[7]!==b?(a=m?async e=>{let{signal:t}=e;if(null!=f)return f.isEnabledByRemoteConfig();return!1}:V.hT,c[8]=a):a=c[8];return!m?null:a}})}"#;
    const LIVE_1106: &str = r#"J8Ro(e,t,n){n.d(t,{},{L:async function(e,t,n,a){let s=q.appServices?.cumberbatch;if(!(null==s||null!=n.automationKind||(0,i.ZJQ)(n.hostId))&&a()&&(0,e$.ie)(e,"4290031608"))try{let i={stack:[],error:void 0,hasError:!1};try{let o=(0,r.mS)(i,await t.getCachedConversationMetadata(n.conversationId),!1);if(!a()||!(0,e$.ie)(e,"4290031608")||o?.streamRole?.role!=="owner"||o.ephemeral||o.sideConversation&&!(0,e$.ie)(e,"1248574746")||(0,tf.N)(o.threadStartKind,o.threadSource)||e.get(tm.D0,n.conversationId)||o.latestTurnId!==n.turnId)return;let l={hostId:n.hostId,threadId:n.conversationId,latestTurnId:n.turnId},u=e.get(G.chatGptAuthenticatedAccountId$),d=e.get(G.o8),c={...l,generationTrigger:"live"},p=(0,r.mS)(i,new th.AX(t=>{a()&&(0,tg.wq)({scope:e,target:c,ineligibility:t})}),!1),h=e.get(t_.S8),f=await (0,ey.P)(s.requestUserMessagePrediction(c,p))}finally{}}catch(e){}}})}"#;
    const COMPOSER_1106: &str = r#"dlg1(e,t,n){var o=n("zTeN"),l=n("eEqo"),s=n("GaA7"),c=n("OWtl"),u=n("RxZZ"),m=n("OMIV");let p=(0,n("Nwp9").m3)("cumberbatch-has-accepted-prediction-1",!1),h=(0,o.un)(c.u,({get:e})=>e(m.JW,"4290031608")&&(0,u.CN)(e,(0,l.W)().enabled)&&null!=s.appServices.cumberbatch),f=(0,o.vP)(d.PR,()=>null);n.d(t,{},{k:h,p})}"#;
    // The module of `appServices` (two chunks ship it, minified differently;
    // not patched since plan version 4), the window's start-up module that
    // stores them (app 26.1111, cut down) and the renderer's app-server
    // request client.
    const SERVICES_1106: &str = r#"GaA7(e,t,r){let n,i;r.r(t),r.d(t,{appHost:()=>n,appServices:()=>i},{setAppHost:function(e){n=e},setAppServices:function(e){i=e}})}"#;
    const SERVICES_1106_B: &str = r#"GaA7(e,p,s){let t,o;s.r(p),s.d(p,{appHost:()=>t,appServices:()=>o},{setAppHost:function(e){t=e},setAppServices:function(e){o=e}})}"#;
    const START_1111: &str = r#"wRZ2(e,t,n){let r;n.d(t,{Y:()=>ee});var a=n("PfPw"),s=n("xS4d"),Q=n("ay3C"),J=n("GaA7");let X={};async function ee(){(0,J.setAppHost)((0,Q.o)(X)),(0,J.setAppServices)(await J.appHost.services),await (0,s.y5)(J.appServices.remoteConnections);let e=await J.appServices.executionHosts?.getDefaultHost();(0,a.GN)(e)}}"#;
    const CLIENT_1106: &str = r#"XyZ1(e,t,n){var A=n("aa"),E=n("bb");class F{hostId;dispatchMessage;useHostRequestScheduler;getThreadAccess;getRequestRejection;requestClientId=(0,A.A)();appServerVersion=null;requestLifecycleListeners=new Set;requestPromises=new Map;sendConfigReadRequestMemoized=E()((e,t,n)=>this.enqueueRequest("config/read",t,n,void 0,e).finally(()=>{this.pendingConfigReadRequests.delete(e)}),{promise:!0,normalizer:([e])=>e});constructor(e,t=null,n=!1,r=()=>void 0,i){this.hostId=e,this.dispatchMessage=t,this.useHostRequestScheduler=n,this.getThreadAccess=r,this.getRequestRejection=i}setAppServerVersion(e){this.appServerVersion=e}}n.d(t,{},{F:()=>F})}"#;
    const CLOUD_1106: &str = r#"hXZ5(e,t,o){var g=o("OMIV");let y=(0,r.un)(h.u,({get:e})=>e(g.JW,"4290031608")&&(0,f.CN)(e,(0,u.W)().enabled)),b=1;o.d(t,{x:()=>y})}"#;

    /// The 26.1103 copies: the same code with other local names.
    fn v1103() -> [String; 3] {
        [
            SETTINGS_1106
                .replace("KM95", "pqJp")
                .replace("m=(0,G.Zj)", "f2=(0,G.Zj)")
                .replace("c[5]!==m", "c[5]!==f2")
                .replace("a=m?", "a=f2?")
                .replace("!m?", "!f2?"),
            LIVE_1106
                .replace("(0,e$.ie)", "(0,ej.ie)")
                .replace("q.appServices", "H.appServices")
                .replace("e.get(G.", "e.get(L."),
            COMPOSER_1106.to_owned(),
        ]
    }

    const FORCED: &str = r#"||globalThis.__superbaSpeedMenu?.gate?.("4290031608")===!0)"#;

    fn by_id(plan: &Plan) -> BTreeMap<&str, &PatchedModule> {
        plan.modules.iter().map(|m| (m.id.as_str(), m)).collect()
    }

    #[test]
    fn forces_the_prediction_gate_at_its_three_checks() {
        let a = chunk(&[UI, REQ, SETTINGS_1106, SERVICES_1106]);
        let b = chunk(&[QUEUE, LIVE_1106, CLOUD_1106, CLIENT_1106, START_1111]);
        let c = chunk(&[COMPOSER_1106, SERVICES_1106_B]);
        let plan = plan_from_chunks([
            ("a.js", a.as_str()),
            ("b.js", b.as_str()),
            ("c.js", c.as_str()),
        ])
        .unwrap();
        assert!(
            !plan.skipped.contains_key(&PatchSet::SpeedMenu)
                && !plan.skipped.contains_key(&PatchSet::Predictions),
            "{:?}",
            plan.skipped
        );
        let m = by_id(&plan);
        assert_eq!(
            m.keys().copied().collect::<Vec<_>>(),
            [
                "J8Ro", "KM95", "XyZ1", "aB12", "cD34", "dlg1", "eF56", "wRZ2"
            ],
            "the cloud check (hXZ5) and the setter module (GaA7) are not patched"
        );
        assert_eq!(m["KM95"].gates, [GateKind::PredictionSettings]);
        // The start-up call stores the services through Superba's proxy.
        assert_eq!(m["wRZ2"].gates, [GateKind::PredictionServices]);
        assert!(
            m["wRZ2"].source.contains(
                "(0,J.setAppHost)((0,Q.o)(X)),(0,J.setAppServices)((s=>globalThis.__superbaSpeedMenu?.services?.(s)??s)(await J.appHost.services)),await (0,s.y5)(J.appServices.remoteConnections);"
            ),
            "{}",
            m["wRZ2"].source
        );
        assert!(m["XyZ1"].source.contains(
            "this.getRequestRejection=i,globalThis.__superbaSpeedMenu?.client?.(this)}setAppServerVersion("
        ), "{}", m["XyZ1"].source);
        assert!(
            m["KM95"]
                .source
                .contains(&format!("m=((0,G.Zj)(\"4290031608\"){FORCED},f=")),
            "{}",
            m["KM95"].source
        );
        let live = &m["J8Ro"].source;
        assert_eq!(m["J8Ro"].gates, [GateKind::PredictionLive]);
        assert!(
            live.contains(&format!(
                "&&a()&&((0,e$.ie)(e,\"4290031608\"){FORCED})try{{"
            )),
            "{live}"
        );
        assert!(
            live.contains(&format!(
                "if(!a()||!((0,e$.ie)(e,\"4290031608\"){FORCED}||o?."
            )),
            "{live}"
        );
        // Other gates in the same function stay.
        assert!(live.contains("!(0,e$.ie)(e,\"1248574746\")||"), "{live}");
        assert!(
            m["dlg1"].source.contains(&format!(
                "({{get:e}})=>(e(m.JW,\"4290031608\"){FORCED}&&(0,u.CN)(e,(0,l.W)().enabled)&&null!=s.appServices.cumberbatch)"
            )),
            "{}",
            m["dlg1"].source
        );
        // A launch gets only the sets it wants.
        let speed = plan
            .select(PatchSets {
                speed_menu: true,
                ..PatchSets::default()
            })
            .unwrap();
        assert_eq!(
            by_id(&speed).keys().copied().collect::<Vec<_>>(),
            ["aB12", "cD34", "eF56"]
        );
        let predictions = plan
            .select(PatchSets {
                predictions: true,
                ..PatchSets::default()
            })
            .unwrap();
        assert_eq!(
            by_id(&predictions).keys().copied().collect::<Vec<_>>(),
            ["J8Ro", "KM95", "XyZ1", "dlg1", "wRZ2"]
        );
        assert_eq!(speed.settle_ids(), ["aB12", "cD34", "eF56"]);
        assert_eq!(predictions.settle_ids(), ["J8Ro"]);
        // The durable guard alone: nothing, this renderer does not loop.
        let guard = PatchSets {
            durable_guard: true,
            ..PatchSets::default()
        };
        assert!(guard.any());
        assert!(!plan.durable_languages_loop);
        assert_eq!(plan.select(guard).unwrap_err().reason, "nothing to patch");
        assert_eq!(
            plan.select(PatchSets::default()).unwrap_err().reason,
            "nothing to patch"
        );
    }

    // The language query of app 26.1123 (Linux 26.1123.92249, its own
    // module): keyed on the host connection's `revision$`.
    const LANGUAGES_1123: &str = r#"aeqi:(function(e,t,n){var r=n("D7Ms"),i=n("Q840"),a=n("rljs"),s=n("CfsC"),o=n("GaA7"),l=n("OWtl");let u=(0,i.vU)(l.u,(e,{get:t})=>{let n=o.appServices?.lsp,i=t(a.kA,e);return{queryKey:["lsp-configured-languages",e,t(i.revision$)],queryFn:null==n?r.hT:()=>n.configuredLanguageIds(e),staleTime:1/0}}),d=(0,i.un)(l.u,({get:e})=>{if(o.appServices?.lsp==null)return!1;let t=e(s.D).map(t=>e(u,t));return!!t.some(({data:e})=>(e?.length??0)>0)||!!t.some(({isPending:e})=>e)&&null});n.d(t,{},{N:u,P:d})})"#;
    // The same query from app 26.1201 on (Linux 26.1201.41126): a host that
    // is not connected keeps its key until it disconnects again.
    const LANGUAGES_1201: &str = r#"aeqi:(function(e,t,n){var r=n("D7Ms"),i=n("Q840"),a=n("rljs"),s=n("CfsC"),o=n("dbK8"),l=n("GaA7"),u=n("OWtl");let d=(0,i.vU)(u.u,(e,{get:t})=>{let n=l.appServices?.lsp,i=t(a.kA,e),s="connected"!==t(i.state$)&&((0,o.C)(e)||t(i.error$)?.code!=="login-required")?{offline:t(i.disconnectCount$)}:{connected:t(i.revision$)};return{queryKey:["lsp-configured-languages",e,s],queryFn:null==n?r.hT:()=>n.configuredLanguageIds(e),staleTime:1/0}});n.d(t,{},{N:d})})"#;

    fn languages_chunk(module: &str) -> String {
        format!("export const __rspack_esm_ids=[2];export const __webpack_modules__={{{module}}};")
    }

    #[test]
    fn the_durable_guard_needs_the_language_loop() {
        let start = chunk(&[SETTINGS_1106, START_1111, CLIENT_1106]);
        let guard = PatchSets {
            durable_guard: true,
            ..PatchSets::default()
        };
        // App 26.1123: the guard takes the services and client hooks, alone
        // or with the predictions.
        let languages = languages_chunk(LANGUAGES_1123);
        let plan =
            plan_from_chunks([("a.js", start.as_str()), ("b.js", languages.as_str())]).unwrap();
        assert!(plan.durable_languages_loop);
        assert!(plan.durable_guard(guard));
        let selected = plan.select(guard).unwrap();
        assert_eq!(
            by_id(&selected).keys().copied().collect::<Vec<_>>(),
            ["XyZ1", "wRZ2"]
        );
        assert!(selected.durable_languages_loop && selected.skipped.is_empty());
        assert_eq!(selected.settle_ids(), ["XyZ1", "wRZ2"]);
        let both = plan
            .select(PatchSets {
                predictions: true,
                durable_guard: true,
                ..PatchSets::default()
            })
            .unwrap();
        assert_eq!(
            by_id(&both).keys().copied().collect::<Vec<_>>(),
            ["KM95", "XyZ1", "wRZ2"]
        );
        // Not wanted (a personal access token): nothing.
        let pat = PatchSets::for_launch(true, true, true);
        assert!(!plan.durable_guard(pat));
        assert_eq!(plan.select(pat).unwrap_err().reason, "nothing to patch");
        // App 26.1201 and later, or a query that is not this one: no loop,
        // so the guard takes nothing.
        for module in [
            LANGUAGES_1201.to_owned(),
            LANGUAGES_1123.replace("configuredLanguageIds(e)", "configuredLanguageIds(t)"),
            LANGUAGES_1123.replace("()=>n.configuredLanguageIds", "()=>o.configuredLanguageIds"),
            LANGUAGES_1123.replace("t(i.revision$)", "t(i.disconnectCount$)"),
        ] {
            let languages = languages_chunk(&module);
            let plan =
                plan_from_chunks([("a.js", start.as_str()), ("b.js", languages.as_str())]).unwrap();
            assert!(!plan.durable_languages_loop, "{module}");
            assert!(!plan.durable_guard(guard));
            assert_eq!(plan.select(guard).unwrap_err().reason, "nothing to patch");
        }
        // The loop without the two hooks: the guard has nothing to patch.
        let speed = chunk(&[UI, REQ, QUEUE]);
        let languages = languages_chunk(LANGUAGES_1123);
        let plan =
            plan_from_chunks([("a.js", speed.as_str()), ("b.js", languages.as_str())]).unwrap();
        assert!(plan.durable_languages_loop);
        assert_eq!(plan.select(guard).unwrap_err().reason, "nothing to patch");
        // A plan cached before the field existed reads as no loop.
        let mut old = serde_json::to_value(&plan).unwrap();
        old.as_object_mut()
            .unwrap()
            .remove("durable_languages_loop");
        let old: Plan = serde_json::from_value(old).unwrap();
        assert!(!old.durable_languages_loop);
    }

    #[test]
    fn a_launch_with_a_personal_access_token_gets_no_patches() {
        for (speed_menu, predictions) in
            [(false, false), (true, false), (false, true), (true, true)]
        {
            let sets = PatchSets::for_launch(speed_menu, predictions, false);
            assert_eq!(
                sets,
                PatchSets {
                    speed_menu,
                    predictions,
                    durable_guard: true,
                    ..PatchSets::default()
                }
            );
            assert!(sets.any());
            let pat = PatchSets::for_launch(speed_menu, predictions, true);
            assert_eq!(pat, PatchSets::default());
            assert!(!pat.any());
        }
    }

    #[test]
    fn the_1103_copies_match_too() {
        let [settings, live, composer] = v1103();
        let text = chunk(&[&settings, &live, &composer, START_1111, CLIENT_1106]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        let m = by_id(&plan);
        assert_eq!(
            m.keys().copied().collect::<Vec<_>>(),
            ["J8Ro", "XyZ1", "dlg1", "pqJp", "wRZ2"]
        );
        assert!(
            m["pqJp"]
                .source
                .contains(&format!("f2=((0,G.Zj)(\"4290031608\"){FORCED},f=")),
            "{}",
            m["pqJp"].source
        );
        assert_eq!(m["J8Ro"].source.matches(FORCED).count(), 2);
        // Without the speed-menu gates that set is skipped, not the plan.
        assert_eq!(
            plan.skipped[&PatchSet::SpeedMenu],
            "ui_access: 0 matches, requirements: 0 matches, queue_default: 0 matches, queue_explicit: 0 matches"
        );
        assert!(!plan.skipped.contains_key(&PatchSet::Predictions));
        let err = plan
            .select(PatchSets {
                speed_menu: true,
                ..PatchSets::default()
            })
            .unwrap_err();
        assert!(
            err.reason.starts_with("ui_access: 0 matches"),
            "{}",
            err.reason
        );
    }

    #[test]
    fn each_prediction_check_stands_on_its_own() {
        // The live check is gone: the other two are still patched.
        let text = chunk(&[
            UI,
            REQ,
            QUEUE,
            SETTINGS_1106,
            COMPOSER_1106,
            START_1111,
            CLIENT_1106,
        ]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        let m = by_id(&plan);
        assert!(m.contains_key("KM95") && m.contains_key("dlg1"));
        assert_eq!(
            plan.skipped[&PatchSet::Predictions],
            "prediction_live: 0 matches"
        );
        // The live function with one of its two checks changed: not patched.
        let once = LIVE_1106.replacen("&&a()&&(0,e$.ie)(e,\"4290031608\")", "&&a()", 1);
        let text = chunk(&[SETTINGS_1106, &once]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        assert!(!by_id(&plan).contains_key("J8Ro"));
        assert_eq!(
            plan.skipped[&PatchSet::Predictions],
            "module J8Ro: prediction_live matches 1 times, prediction_composer: 0 matches, \
             prediction_services: 0 matches, prediction_client: 0 matches"
        );
        // A settings check without its context is not ours.
        let other = SETTINGS_1106.replace("\"cumberbatch-availability\"", "\"other\"");
        let text = chunk(&[&other, COMPOSER_1106]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        assert!(!by_id(&plan).contains_key("KM95"));
        // The composer check with another getter: refused.
        let getter = COMPOSER_1106.replace("=>e(m.JW", "=>x(m.JW");
        let text = chunk(&[SETTINGS_1106, &getter]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        assert!(!by_id(&plan).contains_key("dlg1"));
    }

    #[test]
    fn the_service_and_the_client_go_together() {
        // Without the client the service swap is left out too, and the other
        // way round.
        let text = chunk(&[SETTINGS_1106, START_1111]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        assert!(!by_id(&plan).contains_key("wRZ2"));
        assert!(
            plan.skipped[&PatchSet::Predictions].ends_with(
                "prediction_services: needs prediction_client, prediction_client: 0 matches"
            ),
            "{:?}",
            plan.skipped
        );
        let text = chunk(&[SETTINGS_1106, CLIENT_1106]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        assert!(!by_id(&plan).contains_key("XyZ1"));
        assert!(
            plan.skipped[&PatchSet::Predictions].ends_with(
                "prediction_services: 0 matches, prediction_client: needs prediction_services"
            ),
            "{:?}",
            plan.skipped
        );
        // A constructor storing other fields is not the client.
        let other = CLIENT_1106.replace(
            "this.useHostRequestScheduler=n",
            "this.useHostRequestScheduler=r",
        );
        let text = chunk(&[SETTINGS_1106, START_1111, &other]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        assert!(!by_id(&plan).contains_key("XyZ1") && !by_id(&plan).contains_key("wRZ2"));
        // Services stored by another module than the one read, or by one the
        // module does not import: not the start-up call.
        for other in [
            START_1111.replace(
                "(0,J.setAppServices)(await J.appHost",
                "(0,J.setAppServices)(await Q.appHost",
            ),
            START_1111.replace("J=n(\"GaA7\")", "K=n(\"GaA7\")"),
            START_1111.replace("J.appServices.", "Q.appServices."),
        ] {
            let text = chunk(&[SETTINGS_1106, &other, CLIENT_1106]);
            let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
            assert!(
                !by_id(&plan).contains_key("wRZ2") && !by_id(&plan).contains_key("XyZ1"),
                "{other}"
            );
            assert!(
                plan.skipped[&PatchSet::Predictions].contains(
                    "prediction_services: 0 matches, prediction_client: needs prediction_services"
                ),
                "{:?}",
                plan.skipped
            );
        }
    }

    #[test]
    fn a_prediction_check_in_two_modules_or_a_speed_module_is_skipped() {
        let twice = COMPOSER_1106.replacen("dlg1", "zz99", 1);
        let text = chunk(&[SETTINGS_1106, COMPOSER_1106, &twice]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        let m = by_id(&plan);
        assert!(!m.contains_key("dlg1") && !m.contains_key("zz99"));
        assert!(m.contains_key("KM95"));
        assert!(
            plan.skipped[&PatchSet::Predictions].contains("prediction_composer: 2 matches"),
            "{:?}",
            plan.skipped
        );
        // The settings check inside the speed menu's module: the speed menu
        // keeps it, the prediction check is left out.
        let ui = UI.replacen(
            "return{serviceTierAccess:",
            "let m=(0,G.Zj)(\"4290031608\"),f=Y.appServices.cumberbatch,t2=[\"cumberbatch-availability\"],a2=async()=>f.isEnabledByRemoteConfig();return{serviceTierAccess:",
            1,
        );
        let text = chunk(&[&ui, REQ, QUEUE]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        assert_eq!(by_id(&plan)["aB12"].gates, [GateKind::UiAccess]);
        assert!(!by_id(&plan)["aB12"].source.contains(FORCED));
        assert!(
            plan.skipped[&PatchSet::Predictions]
                .starts_with("module aB12: prediction_settings shares it with the speed menu"),
            "{:?}",
            plan.skipped
        );
    }

    // App 26.1209 (Linux 26.1209.21633), cut down. The entry chunk holds its
    // own module table, now with the `appServices` setter (`GaA7`), and the
    // runtime that registers the other chunks' modules.
    const ENTRY_1209: &str = r#"var e,a,c,d,i={E7Ps(e,a,c){c.d(a,{},{h5:function(e){return`opening:${e}`}})},GaA7(e,a,c){let d,f;c.r(a),c.d(a,{appHost:()=>d,appServices:()=>f},{setAppHost:function(e){d=e},setAppServices:function(e){f=e}})},TpZC(e,a,c){var d=c("WFY2");c.d(a,{},{r:function(e){null!=e&&Promise.resolve(e).catch(e=>{d.v.warning("Desktop action failed",{safe:{},sensitive:{error:e}})})}})}},l={};function u(e){var a=l[e];if(void 0!==a)return a.exports;var c=l[e]={id:e,exports:{}};return i[e].call(c.exports,c,c.exports,u),c.exports}u.m=i,d=e=>{var a,f=e.__webpack_modules__;for(a in f)u.o(f,a)&&(u.m[a]=f[a])};"#;
    // The window's start-up module (`mTGU`, parenthesized): the only
    // `setAppServices` call.
    const START_1209: &str = r#"mTGU:(function(e,t,n){let r,ew={};n.d(t,{Y:()=>eR});var p=n("izap"),s=n("xS4d"),eP=n("ay3C"),eO=n("GaA7");async function eR(){var e;(0,p.x_)(),(0,eO.setAppHost)((0,eP.o)(ew)),(0,eO.setAppServices)(await eO.appHost.services),null!=(e=eO.appServices.applicationMenu)&&(window.showNativeContextMenu=async(t,n)=>({id:(await e.showContextMenu(t,n)).id})),await (0,s.y5)(eO.appServices.remoteConnections)}})"#;
    // The requirements helper, an exported function of its own module since
    // 26.1201 (`G4w3`).
    const REQ_1209: &str = r#"G4w3(e,r,t){var o=t("eWgO"),n=t("mGK9"),i=t("B81s");t.d(r,{},{q:async function(e,r){let t=await (0,n.s)(e,r);if("chatgpt"!==t&&"personalAccessToken"!==t&&"amazonBedrock"!==t)return null;let a=await (0,i.Wr)(e,r,{priority:"critical"});return e.query.setData(i.b9,{authMethod:t,hostId:r},a),(0,o.W6)(a)}})}"#;
    // The "Show predictions" row since 26.1201 (`SrY2`): an atom reads the
    // gate, then the availability query defined before it.
    const SETTINGS_1209: &str = r#"SrY2(e,t,s){s.d(t,{e:()=>f});var a=s("fo2r"),i=s("SPnB"),r=s("GaA7"),o=s("OWtl"),d=s("OMIV"),c=s("jBHQ"),g=s("Kwur");let h={section:"general-settings",id:"general-show-predictions"},m=(0,a.RD)(o.u,({get:e,scope:t})=>{let s=e(i.chatGptAuthenticatedAccountId$),a=e(i.o8);return{queryKey:["cumberbatch-availability",s,a],queryFn:async({signal:e})=>null!=r.appServices.cumberbatch?r.appServices.cumberbatch.isEnabledByRemoteConfig():null!=s&&null!=a&&(await t.queryClient.fetchQuery({queryKey:["cloud-composer-prediction-config",s,a],queryFn:()=>g.Request.safeGet("/wham/predictions/config",{signal:e})})).is_enabled,staleTime:0,retry:!1}}),f=(0,a.i1)(o.u,(e,{get:t})=>{if(!t("search"===e?c.P:d.JW,"4290031608"))return null;let{data:s,isError:a}=t(m);return!0!==s||a?null:h})}"#;

    // The provider of the app's messages of app 26.1209 (`HHvo`, whole).
    const I18N_1209: &str = r#"HHvo:(function(e,t,n){var r=n("alUj"),i=n("niyd"),a=n("iRMi"),s=n("fo2r"),o=n("meUz"),l=n("AApV");n("X1mr");var u=n("yGJW"),d=n("OWtl"),c=n("RxZZ"),p=n("hZax"),h=n("WFY2"),f=n("yC2B"),m=n("BhpD"),g=n("W0tK"),_=n("GrLh");let v="en-US";function y(e){try{return Intl.getCanonicalLocales(e)[0]??e}catch{return v}}function I(e){let t,n=(0,i.c)(3),{children:a}=e,s=(0,c.iK)(o.Szl.localeOverride);return n[0]!==a||n[1]!==s?(t=(0,r.jsx)(E,{localeOverride:s,children:a}),n[0]=a,n[1]=s,n[2]=t):t=n[2],t}function E(e){let t,n,o,c,I,E,A,T,C,S,b,w,P,O=(0,i.c)(30),{children:R,localeOverride:N,initialMessages:k}=e,D=(0,s.gh)(d.u),{data:x}=(0,s.Ul)(m.v),M=(0,p.Ou)("72216192");O[0]!==M?(t=M?.get("enable_i18n",!1),O[0]=M,O[1]=t):t=O[1];let L=t,U=M?.get("locale_source","IDE"),G=x?.ideLocale,F=x?.systemLocale,H=(0,g.sd)(N);e:{if(N){n=N;break e}if("SYSTEM"===U){n=F;break e}if("FIRST_AVAILABLE"===U){if(void 0!==G&&!(0,g.sd)(G)){n=G;break e}if(void 0!==F&&!(0,g.sd)(F)){n=F;break e}n=void 0;break e}n=G}let j=n;O[2]!==j?(o=y((0,g.bW)(j)??v),O[2]=j,O[3]=o):o=O[3];let B=o;n:{if(H){c=void 0;break n}try{let e;O[4]!==j?(e=(0,g.UK)(j),O[4]=j,O[5]=e):e=O[5],c=e}catch{h.v.error("Failed to resolve preferred locale"),c=void 0}}let q=c;O[6]!==q?.locale||O[7]!==B?(I=()=>y(q?.locale??B),O[6]=q?.locale,O[7]=B,O[8]=I):I=O[8],q?.locale,O[9]!==I?(E=I(),O[9]=I,O[10]=E):E=O[10];let Y=E;O[11]!==Y?(A=(0,f.b)(Y),O[11]=Y,O[12]=A):A=O[12];let W=A;O[13]!==Y||O[14]!==W?(T=()=>{document.documentElement.lang=Y,document.documentElement.dir=W},C=[Y,W],O[13]=Y,O[14]=W,O[15]=T,O[16]=C):(T=O[15],C=O[16]),(0,l.useEffect)(T,C);let[K,$]=(0,l.useState)(k??null);O[17]!==q||O[18]!==L||O[19]!==Y||O[20]!==D?(S=()=>{let e=!1;return L&&(async()=>{if(q)try{let t=await (0,g.d5)(q);e||($({locale:Y,messages:t}),(0,u.yy)(D,a.CodexI18nLocaleResolved,{resolvedLocale:Y,bestMatchLocale:q.locale}))}catch{h.v.error("Failed to load locale messages",{safe:{locale:q.locale},sensitive:{}}),e||$(null)}})(),()=>{e=!0}},b=[q,L,Y,D],O[17]=q,O[18]=L,O[19]=Y,O[20]=D,O[21]=S,O[22]=b):(S=O[21],b=O[22]),(0,l.useEffect)(S,b);r:{let e;if(!L){w=void 0;break r}O[23]!==K||O[24]!==Y?(e=null!=K&&y(K.locale)===Y?K.messages:void 0,O[23]=K,O[24]=Y,O[25]=e):e=O[25],w=e}let V=w;return O[26]!==R||O[27]!==V||O[28]!==Y?(P=(0,r.jsx)(_.t,{locale:Y,messages:V,children:R}),O[26]=R,O[27]=V,O[28]=Y,O[29]=P):P=O[29],P}n.d(t,{},{M:function(e){let t,n=(0,i.c)(2),{children:a}=e;return n[0]!==a?(t=(0,r.jsx)(I,{children:a}),n[0]=a,n[1]=t):t=n[1],t}})})"#;
    // The same module of app 26.1123 (whole).
    const I18N_1123: &str = r#"HHvo:(function(e,t,n){var r=n("ABep"),i=n("QosV"),a=n("iRMi"),s=n("Q840"),o=n("DBCl"),l=n("zd8w");n("X1mr");var u=n("yGJW"),d=n("OWtl"),c=n("RxZZ"),p=n("hZax"),h=n("WFY2"),f=n("yC2B"),m=n("BhpD"),g=n("W0tK"),_=n("GrLh");function v(e){try{return Intl.getCanonicalLocales(e)[0]??e}catch{return e}}function y(e){let t,n=(0,i.c)(3),{children:a}=e,s=(0,c.iK)(o.Szl.localeOverride);return n[0]!==a||n[1]!==s?(t=(0,r.jsx)(I,{localeOverride:s,children:a}),n[0]=a,n[1]=s,n[2]=t):t=n[2],t}function I(e){let t,n,o,c,y,I,E,C,A,T,b,S,O,w=(0,i.c)(30),{children:P,localeOverride:R,initialMessages:k}=e,N=(0,s.gh)(d.u),{data:x}=(0,s.Ul)(m.v),D=(0,p.Ou)("72216192");w[0]!==D?(t=D?.get("enable_i18n",!1),w[0]=D,w[1]=t):t=w[1];let M=t,L=D?.get("locale_source","IDE"),U=x?.ideLocale,G=x?.systemLocale,F=(0,g.sd)(R);e:{if(R){n=R;break e}if("SYSTEM"===L){n=G;break e}if("FIRST_AVAILABLE"===L){if(void 0!==U&&!(0,g.sd)(U)){n=U;break e}if(void 0!==G&&!(0,g.sd)(G)){n=G;break e}n=void 0;break e}n=U}let j=n;w[2]!==j?(o=v((0,g.bW)(j)??"en-US"),w[2]=j,w[3]=o):o=w[3];let H=o;n:{if(F){c=void 0;break n}try{let e;w[4]!==j?(e=(0,g.UK)(j),w[4]=j,w[5]=e):e=w[5],c=e}catch{h.v.error("Failed to resolve preferred locale"),c=void 0}}let B=c;w[6]!==B?.locale||w[7]!==H?(y=()=>v(B?.locale??H),w[6]=B?.locale,w[7]=H,w[8]=y):y=w[8],B?.locale,w[9]!==y?(I=y(),w[9]=y,w[10]=I):I=w[10];let q=I;w[11]!==q?(E=(0,f.b)(q),w[11]=q,w[12]=E):E=w[12];let Y=E;w[13]!==q||w[14]!==Y?(C=()=>{document.documentElement.lang=q,document.documentElement.dir=Y},A=[q,Y],w[13]=q,w[14]=Y,w[15]=C,w[16]=A):(C=w[15],A=w[16]),(0,l.useEffect)(C,A);let[W,$]=(0,l.useState)(k??null);w[17]!==B||w[18]!==M||w[19]!==q||w[20]!==N?(T=()=>{let e=!1;return M&&(async()=>{if(B)try{let t=await (0,g.d5)(B);e||($({locale:q,messages:t}),(0,u.yy)(N,a.CodexI18nLocaleResolved,{resolvedLocale:q,bestMatchLocale:B.locale}))}catch{h.v.error("Failed to load locale messages",{safe:{locale:B.locale},sensitive:{}}),e||$(null)}})(),()=>{e=!0}},b=[B,M,q,N],w[17]=B,w[18]=M,w[19]=q,w[20]=N,w[21]=T,w[22]=b):(T=w[21],b=w[22]),(0,l.useEffect)(T,b);r:{let e;if(!M){S=void 0;break r}w[23]!==W||w[24]!==q?(e=null!=W&&v(W.locale)===q?W.messages:void 0,w[23]=W,w[24]=q,w[25]=e):e=w[25],S=e}let K=S;return w[26]!==P||w[27]!==K||w[28]!==q?(O=(0,r.jsx)(_.t,{locale:q,messages:K,children:P}),w[26]=P,w[27]=K,w[28]=q,w[29]=O):O=w[29],O}n.d(t,{},{M:function(e){let t,n=(0,i.c)(2),{children:a}=e;return n[0]!==a?(t=(0,r.jsx)(y,{children:a}),n[0]=a,n[1]=t):t=n[1],t}})})"#;
    // The module creating the app's Statsig client in app 26.1209 (`L5D4`,
    // 91 kB), cut down to the factory, its call and the hook that takes it.
    const STATSIG_1209: &str = r#"L5D4:(function(e,t,n){var c=n("lUMJ");function rZ(e){let r,i,m=(0,s.c)(40);m[24]!==_||m[25]!==G?(r=e=>{let{sdkKey:t,initialUser:n}=e,r=rv(_);if(!r.disableStorage){let e=new nk(t,n,()=>(0,M.ir)(G));r.dataAdapter=e,r.storageProvider=e.storage}return r_(t,n,r,_)},m[24]=_,m[25]=G,m[26]=r):r=m[26],m[27]!==k||m[28]!==q?(i={sdkKey:k,initialUser:q,statsigOptions:null},m[27]=k,m[28]=q,m[29]=i):i=m[29];let{client:Y,isLoading:W}=(0,c.useStatsigInternalClientFactoryAsync)(r,i);return Y}function rg(){}function r_(e,t,n,r){return new c.StatsigClient(e,t,n)}n.d(t,{},{Z:rZ})})"#;
    // App 26.1123's copy (`n0`, the options come with the user).
    const STATSIG_1123: &str = r#"L5D4:(function(e,t,n){var d=n("fJrI");function n2(e){let r,a,f=(0,s.c)(40);f[24]!==L?(r=e=>{let{sdkKey:t,initialUser:n,statsigOptions:r}=e;return n0(t,n,r,L)},f[24]=L,f[25]=r):r=f[25],f[28]!==R||f[30]!==H?(a={sdkKey:R,initialUser:H,statsigOptions:i},f[28]=R,f[30]=H,f[31]=a):a=f[31];let{client:B,isLoading:q}=(0,d.useStatsigInternalClientFactoryAsync)(r,a);return B}function nJ(){}function n0(e,t,n,r){return new d.StatsigClient(e,t,n)}n.d(t,{},{Z:n2})})"#;
    // Two checks of feature gates (browser use, Computer Use), cut down from
    // app 26.1209.
    const BROWSER_1209: &str = r#"yrds(e,t,n){n.d(t,{},{I:function(e){let t=(0,d.Zj)("410262010"),n=(0,h.Zj)("1506311413");return t&&n}})}"#;

    /// The settings row as another chunk of 26.1201 minifies it.
    fn settings_1201() -> String {
        SETTINGS_1209
            .replace("m=(0,a.RD)", "p=(0,a.RD)")
            .replace("t(\"search\"===e?c.P:d.JW", "t(\"search\"===e?d.P:c.JW")
            .replace(
                "let{data:s,isError:a}=t(m);return!0!==s||a?",
                "let{data:n,isError:l}=t(p);return!0!==n||l?",
            )
    }

    /// The client of 26.1209: its dispatcher is `transport`.
    fn client_1209() -> String {
        let (client, _) = parenthesized(
            &CLIENT_1106
                .replacen("XyZ1", "x2vX", 1)
                .replace("hostId;dispatchMessage;", "hostId;transport;")
                .replace("this.dispatchMessage=t", "this.transport=t"),
        );
        client
    }

    /// The live check of 26.1209 (one more condition before the gate).
    fn live_1209() -> String {
        LIVE_1106.replacen("J8Ro", "JWXt", 1).replace(
            "if(!(null==s||null!=n.automationKind",
            "if(!(null==s||\"failed\"===n.status||null!=n.automationKind",
        )
    }

    /// The two places the language rule changes in the provider.
    fn patched_provider(layer: &str, memo: &str, eng: &str, ovr: &str) -> [String; 2] {
        [
            format!(
                "(0,p.Ou)(\"72216192\");{memo}[0]!=={layer}?(t=({layer}?.get(\"enable_i18n\",!1)||globalThis.__superbaSpeedMenu?.i18n?.()===!0),{memo}[0]={layer},{memo}[1]=t):t={memo}[1];"
            ),
            format!(
                "?.systemLocale,{eng}=(0,g.sd)({ovr}={ovr}||(globalThis.__superbaSpeedMenu?.locale?.()??{ovr}));e:{{if({ovr}){{n={ovr};break e}}"
            ),
        ]
    }

    #[test]
    fn plans_the_translations_and_the_statsig_client() {
        for (build, provider, statsig, layer, memo, eng, ovr, factory) in [
            ("1209", I18N_1209, STATSIG_1209, "M", "O", "H", "N", "r_"),
            ("1123", I18N_1123, STATSIG_1123, "D", "w", "F", "R", "n0"),
        ] {
            let text = chunk(&[provider, statsig]);
            let plan = plan_from_chunks([("webview/assets/async/1.js", text.as_str())]).unwrap();
            assert!(
                !plan.skipped.contains_key(&PatchSet::Language),
                "{build}: {:?}",
                plan.skipped
            );
            // No feature gate in these chunks.
            assert_eq!(
                plan.skipped[&PatchSet::Features],
                "feature gates: 0 matches",
                "{build}"
            );
            let m = by_id(&plan);
            assert_eq!(m.keys().copied().collect::<Vec<_>>(), ["HHvo", "L5D4"]);
            assert_eq!(m["HHvo"].gates, [GateKind::Language]);
            assert_eq!(m["L5D4"].gates, [GateKind::StatsigClient]);
            let p = &m["HHvo"].source;
            for part in patched_provider(layer, memo, eng, ovr) {
                assert!(p.contains(&part), "{build}: {part}");
            }
            // Apart from the two changes the copy is the original module.
            let unpatched = p
                .replace("||globalThis.__superbaSpeedMenu?.i18n?.()===!0)", "")
                .replace(&format!("t=({layer}?.get("), &format!("t={layer}?.get("))
                .replace(
                    &format!("{ovr}={ovr}||(globalThis.__superbaSpeedMenu?.locale?.()??{ovr})"),
                    ovr,
                );
            assert_eq!(unpatched, provider, "{build}");
            let function = &provider["HHvo:(".len()..provider.len() - 1];
            assert_eq!(m["HHvo"].original_fnv, fnv1a_utf16(function));
            assert!(m["L5D4"].source.contains(&format!(
                "function {factory}(e,t,n,r){{return (s=>globalThis.__superbaSpeedMenu?.statsig?.(s)??s)(new {}.StatsigClient(e,t,n))}}",
                if build == "1209" { "c" } else { "d" }
            )), "{build}: {}", m["L5D4"].source);
        }
    }

    #[test]
    fn feature_gates_are_found_in_any_chunk() {
        let text = chunk(&[I18N_1209, STATSIG_1209]);
        // A chunk with nothing to patch, holding gate checks only.
        let gates = r#"export const __webpack_modules__={a1(e,t,n){let r=(0,u.Zj)("410065390"),i=(0,O._U)(U.Ye,"410065390"),s=(0,x.Zj)("3693343337"),u=i&&c(w.J,"1186680773"),o=(0,x.Zj)("999")}};"#;
        let plan = plan_from_chunks([("a.js", text.as_str()), ("b.js", gates)]).unwrap();
        assert!(
            !plan.skipped.contains_key(&PatchSet::Features),
            "{:?}",
            plan.skipped
        );
        // In the order of `FEATURE_GATES`.
        assert_eq!(
            plan.feature_gates,
            ["410065390", "3693343337", "1186680773"]
        );
        // A gate id in other text is not a check.
        let other = r#"export const __webpack_modules__={a1(e,t,n){let r="410065390",i={id:"1506311413"}}};"#;
        let plan = plan_from_chunks([("a.js", text.as_str()), ("b.js", other)]).unwrap();
        assert!(plan.feature_gates.is_empty());
    }

    #[test]
    fn the_language_needs_the_statsig_client() {
        let text = chunk(&[UI, REQ, QUEUE, I18N_1209]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        assert_eq!(
            plan.skipped[&PatchSet::Language],
            "language: needs statsig_client"
        );
        assert_eq!(
            plan.skipped[&PatchSet::Features],
            "statsig_client: 0 matches"
        );
        assert!(!by_id(&plan).contains_key("HHvo"));
        // The client alone is planned (the features need nothing else).
        let text = chunk(&[UI, REQ, QUEUE, STATSIG_1209]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        assert!(by_id(&plan).contains_key("L5D4"));
        assert_eq!(plan.skipped[&PatchSet::Language], "language: 0 matches");
    }

    #[test]
    fn other_provider_and_factory_shapes_are_refused() {
        let refused = |provider: &str, statsig: &str| {
            let text = chunk(&[UI, REQ, QUEUE, provider, statsig]);
            let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
            let m = by_id(&plan);
            (m.contains_key("HHvo"), m.contains_key("L5D4"))
        };
        assert_eq!(refused(I18N_1209, STATSIG_1209), (true, true));
        for odd in [
            // The props bound with `const`: the override cannot be assigned.
            I18N_1209.replace(
                "let t,n,o,c,I,E,A,T,C,S,b,w,P,O=",
                "const t,n,o,c,I,E,A,T,C,S,b,w,P,O=",
            ),
            // Another prop than the app's setting.
            I18N_1209.replace("localeOverride:N", "locale:N"),
            // The flag on by default (no reason to force it).
            I18N_1209.replace("get(\"enable_i18n\",!1)", "get(\"enable_i18n\",!0)"),
            // Another layer.
            I18N_1209.replace("(\"72216192\")", "(\"72216193\")"),
            // The override is not the first choice.
            I18N_1209.replace("e:{if(N){n=N;break e}", "e:{if(G){n=N;break e}"),
            // Another variable checked for English.
            I18N_1209.replace("H=(0,g.sd)(N);", "H=(0,g.sd)(G);"),
            // The locale info read from elsewhere.
            I18N_1209.replace("{data:x}=(0,s.Ul)(m.v)", "x=(0,s.Ul)(m.v)"),
        ] {
            assert_eq!(refused(&odd, STATSIG_1209), (false, true), "{odd}");
        }
        for odd in [
            // The arguments passed on in another order.
            STATSIG_1209.replace("new c.StatsigClient(e,t,n)", "new c.StatsigClient(t,e,n)"),
            // A factory nobody passes to the Statsig hook.
            STATSIG_1209.replace(
                "useStatsigInternalClientFactoryAsync)(r,i)",
                "useOther)(r,i)",
            ),
            // A factory that is not the one the app calls.
            STATSIG_1209.replace("return r_(t,n,r,_)}", "return rq(t,n,r,_)}"),
        ] {
            assert_eq!(refused(I18N_1209, &odd), (false, false), "{odd}");
        }
    }

    #[test]
    fn the_language_and_features_select_their_modules() {
        let text = chunk(&[UI, REQ, QUEUE, I18N_1209, STATSIG_1209, BROWSER_1209]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        let ids = |sets: PatchSets| -> Vec<String> {
            plan.select(sets)
                .map(|p| p.modules.into_iter().map(|m| m.id).collect())
                .unwrap_or_default()
        };
        let language = PatchSets {
            language: LaunchLanguage::Detect,
            ..PatchSets::default()
        };
        assert_eq!(ids(language), ["HHvo", "L5D4"]);
        let features = PatchSets {
            features: true,
            ..PatchSets::default()
        };
        assert_eq!(ids(features), ["L5D4"]);
        assert!(ids(PatchSets::default()).is_empty());
        let selected = plan.select(features).unwrap();
        assert_eq!(selected.feature_gates, ["410262010", "1506311413"]);
        // A personal access token: neither.
        let options = superba_core::LaunchOptions {
            language: LaunchLanguage::Locale(superba_core::Locale::ZhCn),
            features: true,
            ..Default::default()
        };
        let pat = PatchSets::of_launch(&options, true);
        assert!(!pat.has(PatchSet::Language) && !pat.features && !pat.any());
        let key = PatchSets::of_launch(&options, false);
        assert!(key.has(PatchSet::Language) && key.features && key.durable_guard);
        assert!(!key.speed_menu && !key.predictions);
    }

    #[test]
    fn splits_entry_chunk_tables() {
        let text = "var e,a,c,i={E7Ps(e,a,c){c.d(a,{},{h5:function(e){return`}${e}`}})},\"x-1\":(function(e){return\"}\"}),12(e){}},l={};function u(e){return i[e].call()}u.m=i;";
        let f = chunk_factories(text).unwrap();
        assert_eq!(
            f.iter()
                .map(|f| (f.key, f.source, f.in_entry_table()))
                .collect::<Vec<_>>(),
            [
                (
                    "E7Ps",
                    "E7Ps(e,a,c){c.d(a,{},{h5:function(e){return`}${e}`}})}",
                    true
                ),
                ("\"x-1\"", "function(e){return\"}\"}", true),
                ("12", "12(e){}", true),
            ]
        );
        let f = chunk_factories(ENTRY_1209).unwrap();
        assert_eq!(
            f.iter().map(|f| f.key).collect::<Vec<_>>(),
            ["E7Ps", "GaA7", "TpZC"]
        );
        // Other chunks' tables are registered by assignment.
        assert!(!chunk_factories(&chunk(&["aa(e){}"])).unwrap()[0].in_entry_table());
        // Other first statements are no module table.
        for other in [
            "let e,i={aa(e){}};",
            "!function(){var e,i={aa(e){}}}();",
            "var e=1,i={aa(e){}};",
            "x();var e,i={aa(e){}};",
        ] {
            assert_eq!(chunk_factories(other), None, "{other}");
        }
    }

    #[test]
    fn plans_the_1209_shapes() {
        // The queue gates read as in 26.1120.
        let queue = QUEUE_1120.replacen("Q4vP", "Euaq", 1);
        let main = chunk(&[&queue, &live_1209(), &client_1209(), START_1209]);
        let ui = chunk(&[&UI.replace("aB12", "ipV4"), SETTINGS_1209]);
        let more = chunk(&[REQ_1209, COMPOSER_1106, &settings_1201()]);
        let statsig = chunk(&[I18N_1209, STATSIG_1209, BROWSER_1209]);
        let plan = plan_from_chunks([
            ("webview/assets/348410.f9b642d3b6.js", ENTRY_1209),
            ("webview/assets/async/448563.js", main.as_str()),
            ("webview/assets/async/118736.js", ui.as_str()),
            ("webview/assets/async/333098.js", more.as_str()),
            ("webview/assets/async/448564.js", statsig.as_str()),
        ])
        .unwrap();
        assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
        let m = by_id(&plan);
        assert_eq!(
            m.keys().copied().collect::<Vec<_>>(),
            [
                "Euaq", "G4w3", "HHvo", "JWXt", "L5D4", "SrY2", "dlg1", "ipV4", "mTGU", "x2vX"
            ],
            "nothing of the entry chunk"
        );
        assert_eq!(plan.feature_gates, ["410262010", "1506311413"]);
        assert!(m["G4w3"].source.contains(r#"if("chatgpt"!==t&&"personalAccessToken"!==t&&"amazonBedrock"!==t&&!(globalThis.__superbaSpeedMenu?.allow?.(r,t)===!0))return null;"#), "{}", m["G4w3"].source);
        assert_eq!(
            m["Euaq"].gates,
            [GateKind::QueueDefault, GateKind::QueueExplicit]
        );
        // Both copies of the settings row, each with its own names.
        let settings: Vec<&PatchedModule> =
            plan.modules.iter().filter(|m| m.id == "SrY2").collect();
        assert_eq!(settings.len(), 2);
        assert!(settings[0].source.contains(&format!(
            "(e,{{get:t}})=>{{if(!(t(\"search\"===e?c.P:d.JW,\"4290031608\"){FORCED})return null;let{{data:s,isError:a}}=t(m);"
        )), "{}", settings[0].source);
        assert!(settings[1].source.contains(&format!(
            "(e,{{get:t}})=>{{if(!(t(\"search\"===e?d.P:c.JW,\"4290031608\"){FORCED})return null;let{{data:n,isError:l}}=t(p);"
        )), "{}", settings[1].source);
        assert_eq!(m["JWXt"].source.matches(FORCED).count(), 2);
        let start = &m["mTGU"].source;
        assert!(
            start.starts_with("mTGU:(function(e,t,n){") && start.ends_with("}})"),
            "{start}"
        );
        assert!(start.contains(
            "(0,eO.setAppHost)((0,eP.o)(ew)),(0,eO.setAppServices)((s=>globalThis.__superbaSpeedMenu?.services?.(s)??s)(await eO.appHost.services)),null!=(e=eO.appServices.applicationMenu)"
        ), "{start}");
        assert!(m["x2vX"].source.contains(
            "this.hostId=e,this.transport=t,this.useHostRequestScheduler=n,this.getThreadAccess=r,this.getRequestRejection=i,globalThis.__superbaSpeedMenu?.client?.(this)}"
        ), "{}", m["x2vX"].source);
        let script = super::super::document_script(&plan, PatchSets::default());
        assert!(
            script.contains("{mTGU:(function(e,t,n){let r,ew={};"),
            "{script}"
        );
    }

    /// A module of the 26.1212 renderer (Linux 26.1212.21740), as it ships
    /// (`<id>.js`) or cut down to what the rules read (`<id>.cut.js`); see
    /// `tests/fixtures/renderer-26.1212/`.
    macro_rules! r1212 {
        ($file:literal) => {
            include_str!(concat!("../../tests/fixtures/renderer-26.1212/", $file)).trim_end()
        };
    }

    /// The chunks of a 26.1212 renderer: the bundle calls its own modules'
    /// exports as `m.f(...)`, no longer `(0,m.f)(...)`, the composer's sign-in
    /// check is a function of its module, the start-up stores the services
    /// filtered to the main process's RPC version, and the composer remembers
    /// a speed per model.
    fn chunks_1212() -> Vec<(&'static str, String)> {
        vec![
            ("webview/assets/348410.db75a7f5a0.js", ENTRY_1209.to_owned()),
            (
                "webview/assets/async/785732.js",
                chunk(&[
                    r1212!("HHvo.js"),
                    r1212!("IVI3.cut.js"),
                    r1212!("msrT.cut.js"),
                    r1212!("jWtu.cut.js"),
                    r1212!("x2vX.cut.js"),
                ]),
            ),
            (
                "webview/assets/async/4635.js",
                chunk(&[r1212!("ipV4.js"), r1212!("laKk.js")]),
            ),
            (
                "webview/assets/async/566582.js",
                chunk(&[r1212!("ay3C.js")]),
            ),
            (
                "webview/assets/async/508658.js",
                chunk(&[r1212!("dlg1.js")]),
            ),
            (
                "webview/assets/async/323384.js",
                chunk(&[r1212!("SrY2.js"), r1212!("G4w3.js")]),
            ),
            (
                "webview/assets/async/333098.js",
                chunk(&[r1212!("SrY2.333098.js"), BROWSER_1209]),
            ),
        ]
    }

    fn plan_1212(chunks: &[(&'static str, String)]) -> std::result::Result<Plan, NoPlan> {
        plan_from_chunks(chunks.iter().map(|(p, t)| (*p, t.as_str())))
    }

    #[test]
    fn plans_the_1212_shapes() {
        let plan = plan_1212(&chunks_1212()).unwrap();
        assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
        let m = by_id(&plan);
        assert_eq!(
            m.keys().copied().collect::<Vec<_>>(),
            [
                "G4w3", "HHvo", "IVI3", "SrY2", "ay3C", "dlg1", "ipV4", "jWtu", "laKk", "msrT",
                "x2vX"
            ],
            "nothing of the entry chunk"
        );
        // The composer's speed menu: the hook's own value of the check.
        assert_eq!(m["ipV4"].gates, [GateKind::UiAccess]);
        assert!(m["ipV4"].source.contains(
            "y=v?.authMethod;m[0]!==y?(l=s(y),m[0]=y,m[1]=l):l=m[1];let E=(l||globalThis.__superbaSpeedMenu?.allow?.(h,y)===!0),M=v?.authMethod??null;"
        ), "{}", m["ipV4"].source);
        // The check itself (also used elsewhere) is not changed.
        assert!(m["ipV4"].source.contains(
            r#"function s(e){return"chatgpt"===e||"personalAccessToken"===e||"amazonBedrock"===e}"#
        ));
        assert!(m["G4w3"].source.contains(r#"if("chatgpt"!==n&&"personalAccessToken"!==n&&"amazonBedrock"!==n&&!(globalThis.__superbaSpeedMenu?.allow?.(t,n)===!0))return null;"#), "{}", m["G4w3"].source);
        assert_eq!(
            m["IVI3"].gates,
            [GateKind::QueueDefault, GateKind::QueueExplicit]
        );
        assert!(m["IVI3"].source.contains(r#"return n.account?.type==="chatgpt"||n.account?.type==="amazonBedrock"||globalThis.__superbaSpeedMenu?.allow?.(e.getHostId(),n.account?.type)===!0},e.getThreadModelProvider(r))},async writeServiceTier("#), "{}", m["IVI3"].source);
        assert!(m["IVI3"].source.contains(r#"return (t?.type==="chatgpt"||t?.type==="amazonBedrock"||h===e.getHostId()&&globalThis.__superbaSpeedMenu?.allow?.(h,t?.type)===!0&&typeof i.isUsingCopilotInference=="function"&&!(await i.isUsingCopilotInference()))?d.serviceTier:null"#), "{}", m["IVI3"].source);
        // The speed remembered per model comes back for the API key too.
        assert_eq!(m["laKk"].gates, [GateKind::ModelSpeed]);
        assert!(m["laKk"].source.contains(
            "let f=o.D(r,u);if(null==f||!(d.U(l.authMethod)||globalThis.__superbaSpeedMenu?.allow?.(t,l.authMethod)===!0))return{tier:null,owner:a};let c={hostId:t,authMethod:l.authMethod}"
        ), "{}", m["laKk"].source);
        // Predictions: the three checks in their `m.f(...)` form.
        let settings: Vec<&PatchedModule> =
            plan.modules.iter().filter(|m| m.id == "SrY2").collect();
        assert_eq!(settings.len(), 2, "both copies");
        assert!(settings[0].source.contains(&format!(
            "f=a.i(l.u,(e,{{get:t}})=>{{if(!(t(\"search\"===e?c.P:d.J,\"4290031608\"){FORCED})return null;let{{data:s,isError:a}}=t(m);"
        )), "{}", settings[0].source);
        assert!(settings[1].source.contains(&format!(
            "(e,{{get:t}})=>{{if(!(t(\"search\"===e?c.P:d.J,\"4290031608\"){FORCED})return null;let{{data:s,isError:i}}=t(m);"
        )), "{}", settings[1].source);
        assert!(m["dlg1"].source.contains(&format!(
            "f=l.u(c.u,({{get:e}})=>(e(m.J,\"4290031608\"){FORCED}&&d.C(e,r.W().enabled)&&null!=s.appServices.cumberbatch)"
        )), "{}", m["dlg1"].source);
        assert_eq!(m["msrT"].source.matches(FORCED).count(), 2);
        assert!(
            m["msrT"].source.contains(&format!(
                "l.qP(n.hostId))&&a()&&(tr.i(e,\"4290031608\"){FORCED})try"
            )),
            "{}",
            m["msrT"].source
        );
        // The services where the start-up stores them, after the RPC filter.
        let start = &m["ay3C"].source;
        assert!(
            start.starts_with("ay3C:(function(e,t,i){") && start.ends_with("return a(e)}})})"),
            "{start}"
        );
        assert!(start.contains(
            r#"K:async function(e){let t=a(e);l.setAppHost(t),l.setAppServices((s=>globalThis.__superbaSpeedMenu?.services?.(s)??s)(r.M(await t.services,"public")))}"#
        ), "{start}");
        assert!(
            m["x2vX"].source.contains(
                "this.getRequestRejection=i,globalThis.__superbaSpeedMenu?.client?.(this)}"
            ),
            "{}",
            m["x2vX"].source
        );
        // The language and the Statsig client.
        assert!(m["HHvo"].source.contains(
            r#"D=p.O("72216192");O[0]!==D?(t=(D?.get("enable_i18n",!1)||globalThis.__superbaSpeedMenu?.i18n?.()===!0),O[0]=D,O[1]=t):t=O[1];"#
        ), "{}", m["HHvo"].source);
        assert!(
            m["HHvo"].source.contains(
                "H=_.s(N=N||(globalThis.__superbaSpeedMenu?.locale?.()??N));e:{if(N){n=N;break e}"
            ),
            "{}",
            m["HHvo"].source
        );
        assert!(m["jWtu"].source.contains(
            "function rv(e,t,n,r){return (s=>globalThis.__superbaSpeedMenu?.statsig?.(s)??s)(new c.StatsigClient(e,t,n))}"
        ), "{}", m["jWtu"].source);
        assert_eq!(plan.feature_gates, ["410262010", "1506311413"]);
        // The window is ready once the four speed gates are in; the speed
        // remembered per model is not waited for.
        assert_eq!(plan.settle_ids(), ["G4w3", "IVI3", "ipV4"]);
        let speed = plan
            .select(PatchSets {
                speed_menu: true,
                ..PatchSets::default()
            })
            .unwrap();
        assert_eq!(
            by_id(&speed).keys().copied().collect::<Vec<_>>(),
            ["G4w3", "IVI3", "ipV4", "laKk"]
        );
    }

    /// A module of the 26.1215 renderer (Linux 26.1215.22330); see
    /// `tests/fixtures/renderer-26.1215/`.
    macro_rules! r1215 {
        ($file:literal) => {
            include_str!(concat!("../../tests/fixtures/renderer-26.1215/", $file)).trim_end()
        };
    }

    /// The chunks of a 26.1215 renderer: the 26.1212 ones with the composer
    /// hook that writes its default host as `"local"` and the request client
    /// whose constructor takes a sixth parameter (`deleteCloudThread`).
    fn chunks_1215() -> Vec<(&'static str, String)> {
        chunks_1212()
            .into_iter()
            .map(|(path, text)| {
                let text = text
                    .replace(r1212!("ipV4.js"), r1215!("ipV4.js"))
                    .replace(r1212!("x2vX.cut.js"), r1215!("FZea.cut.js"));
                (path, text)
            })
            .collect()
    }

    #[test]
    fn plans_the_1215_shapes() {
        let chunks = chunks_1215();
        assert!(chunks.iter().any(|(_, t)| t.contains("hostId??\"local\"")));
        let plan = plan_1212(&chunks).unwrap();
        assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
        let m = by_id(&plan);
        // The composer's speed menu: the host is the literal default.
        assert_eq!(m["ipV4"].gates, [GateKind::UiAccess]);
        assert!(m["ipV4"].source.contains(
            "p=e?.hostId??\"local\",m=i.t(p),v=m?.authMethod;g[0]!==v?(l=d(v),g[0]=v,g[1]=l):l=g[1];let h=(l||globalThis.__superbaSpeedMenu?.allow?.(p,v)===!0),w=m?.authMethod??null;"
        ), "{}", m["ipV4"].source);
        // The client registers itself once its last field is stored.
        assert_eq!(m["FZea"].gates, [GateKind::PredictionClient]);
        assert!(m["FZea"].source.contains(
            "this.getRequestRejection=i,this.deleteCloudThread=a,globalThis.__superbaSpeedMenu?.client?.(this)}"
        ), "{}", m["FZea"].source);
        assert_eq!(plan.settle_ids(), ["G4w3", "IVI3", "ipV4"]);
    }

    #[test]
    fn the_1215_client_stores_each_extra_parameter() {
        let changed = |from: &str, to: &str| -> Plan {
            let chunks: Vec<_> = chunks_1215()
                .into_iter()
                .map(|(p, t)| (p, t.replace(from, to)))
                .collect();
            plan_1212(&chunks).unwrap()
        };
        let not_matched =
            "prediction_services: needs prediction_client, prediction_client: 0 matches";
        // A parameter stored under another value, not stored, stored twice or
        // reusing a name of the first five: not the client.
        for (from, to) in [
            ("this.deleteCloudThread=a}", "this.deleteCloudThread=i}"),
            (",this.deleteCloudThread=a}", "}"),
            (
                "this.deleteCloudThread=a}",
                "this.deleteCloudThread=a,this.x=a}",
            ),
            ("r=()=>void 0,i,a){", "r=()=>void 0,i,a,b){"),
            ("r=()=>void 0,i,a){", "r=()=>void 0,i,e){"),
        ] {
            let plan = changed(from, to);
            assert_eq!(
                plan.skipped.get(&PatchSet::Predictions).map(String::as_str),
                Some(not_matched),
                "{from} -> {to}"
            );
            assert!(plan.patches(GateKind::UiAccess), "{from} -> {to}");
        }
        // Two extra parameters, each stored in order: the client.
        let chunks: Vec<_> = chunks_1215()
            .into_iter()
            .map(|(p, t)| {
                (
                    p,
                    t.replace("r=()=>void 0,i,a){", "r=()=>void 0,i,a,b){")
                        .replace(
                            "this.deleteCloudThread=a}",
                            "this.deleteCloudThread=a,this.other=b}",
                        ),
                )
            })
            .collect();
        let plan = plan_1212(&chunks).unwrap();
        assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
        assert!(by_id(&plan)["FZea"].source.contains(
            "this.deleteCloudThread=a,this.other=b,globalThis.__superbaSpeedMenu?.client?.(this)}"
        ));
    }

    #[test]
    fn the_speed_remembered_per_model_goes_with_the_menu() {
        // A second module with the same check: the menu is still patched,
        // the remembered speed is not.
        let mut chunks = chunks_1212();
        chunks.push((
            "webview/assets/async/1.js",
            chunk(&[&r1212!("laKk.js").replacen("laKk", "zzz1", 1)]),
        ));
        let plan = plan_1212(&chunks).unwrap();
        assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
        assert!(plan.patches(GateKind::UiAccess));
        assert!(!plan.patches(GateKind::ModelSpeed));
        // Without the menu (no UI access check), the remembered speed alone
        // is not patched either.
        let chunks: Vec<_> = chunks_1212()
            .into_iter()
            .map(|(p, t)| {
                (
                    p,
                    t.replace(
                        "function s(e){return\"chatgpt\"===e",
                        "function s(e){return\"chatgpt\"==e",
                    ),
                )
            })
            .collect();
        let plan = plan_1212(&chunks).unwrap();
        assert_eq!(
            plan.skipped.get(&PatchSet::SpeedMenu).map(String::as_str),
            Some("ui_access: 0 matches")
        );
        assert!(!plan.patches(GateKind::ModelSpeed));
        assert!(!plan.patches(GateKind::Requirements));
        // Builds before 26.1212 have no such check: the menu is patched as
        // before (see `plans_the_1209_shapes`).
    }

    #[test]
    fn the_1212_shapes_need_their_context() {
        let changed = |from: &str, to: &str| -> Plan {
            let chunks: Vec<_> = chunks_1212()
                .into_iter()
                .map(|(p, t)| (p, t.replace(from, to)))
                .collect();
            plan_1212(&chunks).unwrap()
        };
        // A member call (`o.tr.i(...)`) is not the gate check.
        let plan = changed("&&tr.i(e,\"4290031608\")", "&&o.tr.i(e,\"4290031608\")");
        assert_eq!(
            plan.skipped.get(&PatchSet::Predictions).map(String::as_str),
            Some("module msrT: prediction_live matches 1 times"),
        );
        // The hook must read the module's own sign-in check.
        let plan = changed("(l=s(y),m[0]=y", "(l=q(y),m[0]=y");
        assert_eq!(
            plan.skipped.get(&PatchSet::SpeedMenu).map(String::as_str),
            Some("ui_access: 0 matches")
        );
        // ... with the host it reads the requirements for.
        let plan = changed("t={authMethod:M,hostId:h}", "t={authMethod:M,hostId:p}");
        assert!(!plan.patches(GateKind::UiAccess));
        // The services stored must be those of the host just created.
        let plan = changed("r.M(await t.services,", "r.M(await e.services,");
        assert_eq!(
            plan.skipped.get(&PatchSet::Predictions).map(String::as_str),
            Some("prediction_services: 0 matches, prediction_client: needs prediction_services"),
        );
        // The remembered speed's host must be bound in its function.
        let plan = changed(
            "let c={hostId:t,authMethod:l.authMethod}",
            "let c={hostId:zq,authMethod:l.authMethod}",
        );
        assert!(plan.patches(GateKind::UiAccess));
        assert!(!plan.patches(GateKind::ModelSpeed));
    }

    #[test]
    fn a_gate_in_an_entry_chunk_is_not_patched() {
        let entry = |modules: &[&str]| {
            format!(
                "var e,a,i={{{}}},l={{}};function u(e){{return i[e].call()}}u.m=i,a=e=>e.__webpack_modules__;",
                modules.join(",")
            )
        };
        let rest = chunk(&[REQ, QUEUE, SETTINGS_1106]);
        let renamed = UI.replace("hh", "kk");
        // In the entry chunk only, in both (the same source, listed first or
        // second) or minified differently: the speed menu is not patched,
        // the predictions are.
        let only = entry(&[UI]);
        let async_ui = chunk(&[UI]);
        let other_ui = entry(&[&renamed]);
        for chunks in [
            vec![only.as_str()],
            vec![async_ui.as_str(), only.as_str()],
            vec![only.as_str(), async_ui.as_str()],
            vec![async_ui.as_str(), other_ui.as_str()],
        ] {
            let mut all: Vec<(&str, &str)> =
                chunks.iter().map(|c| ("webview/assets/1.js", *c)).collect();
            all.push(("webview/assets/async/2.js", rest.as_str()));
            let plan = plan_from_chunks(all).unwrap();
            let m = by_id(&plan);
            assert_eq!(
                plan.skipped[&PatchSet::SpeedMenu],
                "module aB12 is in an entry chunk"
            );
            assert!(!m.contains_key("aB12") && !m.contains_key("cD34") && !m.contains_key("eF56"));
            assert!(m.contains_key("KM95"));
        }
        // A prediction check there leaves the others.
        let text = entry(&[COMPOSER_1106]);
        let rest = chunk(&[SETTINGS_1106, &live_1209()]);
        let plan = plan_from_chunks([
            ("webview/assets/1.js", text.as_str()),
            ("webview/assets/async/2.js", rest.as_str()),
        ])
        .unwrap();
        assert_eq!(
            by_id(&plan).keys().copied().collect::<Vec<_>>(),
            ["JWXt", "KM95"]
        );
        assert!(
            plan.skipped[&PatchSet::Predictions].starts_with("module dlg1 is in an entry chunk"),
            "{:?}",
            plan.skipped
        );
        // An entry chunk with a gate that cannot be split: no plan.
        let broken = entry(&[UI, "aa:(function(e){}"]);
        assert_eq!(
            plan_from_chunks([("webview/assets/1.js", broken.as_str())])
                .unwrap_err()
                .reason,
            "cannot split webview/assets/1.js"
        );
    }

    #[test]
    fn the_settings_row_reads_the_availability_query() {
        for other in [
            // Another atom than the availability query.
            SETTINGS_1209.replace("=t(m);return", "=t(h);return"),
            // Another query.
            SETTINGS_1209.replace("\"cumberbatch-availability\"", "\"other\""),
            // Not the app's prediction service.
            SETTINGS_1209.replace(".isEnabledByRemoteConfig()", ".isEnabled()"),
            // Another getter.
            SETTINGS_1209.replace("if(!t(\"search\"", "if(!x(\"search\""),
            // Another result.
            SETTINGS_1209.replace("return!0!==s||a?", "return!0!==a||s?"),
        ] {
            let text = chunk(&[&other, COMPOSER_1106]);
            let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
            assert!(!by_id(&plan).contains_key("SrY2"), "{other}");
            assert!(
                plan.skipped[&PatchSet::Predictions].starts_with("prediction_settings: 0 matches"),
                "{:?}",
                plan.skipped
            );
        }
        // Both forms of the row in one bundle: two modules, none patched.
        let text = chunk(&[SETTINGS_1106, SETTINGS_1209, COMPOSER_1106]);
        let plan = plan_from_chunks([("a.js", text.as_str())]).unwrap();
        assert_eq!(by_id(&plan).keys().copied().collect::<Vec<_>>(), ["dlg1"]);
        assert!(
            plan.skipped[&PatchSet::Predictions].starts_with("prediction_settings: 2 matches"),
            "{:?}",
            plan.skipped
        );
    }

    #[test]
    fn fnv_matches_known_values() {
        assert_eq!(fnv1a_utf16(""), 0x811c_9dc5);
        assert_eq!(fnv1a_utf16("a"), 0xe40c_292c);
    }
}
