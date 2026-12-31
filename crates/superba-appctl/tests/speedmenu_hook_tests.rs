#![allow(missing_docs)]
//! The page hook's durable guard runs in Node against a stubbed window (the
//! app services, the local app-server client) with the script a launch
//! registers. It covers an API-key session, the official sign-in, a personal
//! access token, a missing service or client, a failing check and the
//! predictions alongside. Skipped when `node` is not on PATH.

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};
use superba_appctl::speedmenu::{PatchSets, Plan, document_script, plan::PLAN_VERSION};

/// The stubbed window. `mode` picks the local sign-in (`apikey` by default)
/// and what is missing or failing. The script asks `lsp` for the languages
/// of several hosts through the services the hook returns, and prints what
/// came back, every call the stubs saw and the hook's state.
const HARNESS: &str = r#"
import fs from "node:fs";
const [mode, file] = process.argv.slice(2);
const has = (flag) => mode.split(",").includes(flag);
const calls = [];
globalThis.location = { href: "app://-/index.html" };
(0, eval)(fs.readFileSync(file, "utf8"));
const hook = globalThis.__superbaSpeedMenu;
const method = has("chatgpt") ? "chatgpt" : has("pat") ? "personalAccessToken"
  : has("apiKey") ? "apiKey" : has("unknown") ? null : "apikey";
const lsp = {
  configuredLanguageIds(host) {
    calls.push(["lsp", host]);
    return Promise.resolve(["typescript"]);
  },
  status(query) {
    calls.push(["status", query]);
    return Promise.resolve({ state: "ready" });
  },
};
const services = {
  remoteConnections: {
    setAutoConnect(x) { calls.push(["setAutoConnect", x]); return Promise.resolve({ state: "disconnected" }); },
    getState(x) { calls.push(["getState", x]); return Promise.resolve({ state: "disconnected" }); },
  },
};
if (!has("no-lsp")) services.lsp = lsp;
if (has("predictions")) {
  services.cumberbatch = {
    isEnabledByRemoteConfig: async () => false,
    requestUserMessagePrediction: async () => null,
  };
}
const local = {
  hostId: "local",
  dispatchMessage() {},
  sendRequest(name, params, options) {
    calls.push(["request", name, params, options]);
    if (has("auth-fails")) return Promise.reject(new Error("the app-server is starting"));
    return Promise.resolve({ authMethod: method, requiresOpenaiAuth: true });
  },
};
const out = { results: {}, calls, checks: {} };
const s = hook.services(services);
out.checks.swapped = s !== services;
const ask = async (host) => {
  try { return await s.lsp.configuredLanguageIds(host); } catch (e) { return { error: String(e && e.message) }; }
};
if (has("late-client")) out.results.beforeClient = await ask("durable");
if (!has("no-client")) {
  hook.client({ hostId: "durable", dispatchMessage() {}, sendRequest() { calls.push(["durable-request"]); return Promise.resolve({}); } });
  hook.client(local);
}
if (has("no-lsp")) {
  out.results.lsp = s.lsp === undefined ? "missing" : "present";
} else {
  out.results.durable = await ask("durable");
  out.results.local = await ask("local");
  out.results.remote = await ask("remote-ssh-config:box");
  out.results.durableAgain = await ask("durable");
  out.checks.sameLsp = s.lsp === s.lsp;
  out.checks.status = (await s.lsp.status({ hostId: "durable" })).state;
}
out.checks.sameRemoteConnections = s.remoteConnections === services.remoteConnections;
if (has("predictions")) out.checks.predictionsOn = await s.cumberbatch.isEnabledByRemoteConfig();
out.state = hook.state;
console.log(JSON.stringify(out));
process.exit(0);
"#;

fn node() -> Option<&'static str> {
    Command::new("node")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|_| "node")
}

/// The script a launch registers for a renderer with the language loop and
/// no module to swap.
fn script(sets: PatchSets) -> String {
    let plan = Plan {
        version: PLAN_VERSION,
        modules: Vec::new(),
        skipped: Default::default(),
        durable_languages_loop: true,
        feature_gates: Vec::new(),
    };
    document_script(&plan, sets)
}

fn guard() -> PatchSets {
    PatchSets::for_launch(false, false, false)
}

fn run(dir: &Path, script: &str, mode: &str) -> Value {
    let harness = dir.join("harness.mjs");
    std::fs::write(&harness, HARNESS).unwrap();
    let file = dir.join("hook.js");
    std::fs::write(&file, script).unwrap();
    let out = Command::new("node")
        .arg(&harness)
        .arg(mode)
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{mode}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{mode}: {e}: {}", String::from_utf8_lossy(&out.stdout)))
}

/// The calls the stubs saw, by kind.
fn kinds(v: &Value) -> Vec<&str> {
    v["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c[0].as_str().unwrap())
        .collect()
}

/// The hosts whose languages reached the app's `lsp`.
fn asked(v: &Value) -> Vec<&str> {
    v["calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c[0] == "lsp")
        .map(|c| c[1].as_str().unwrap())
        .collect()
}

#[test]
fn an_api_key_session_answers_for_the_durable_host_only() {
    if node().is_none() {
        eprintln!("node not found: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for mode in ["apikey", "apiKey"] {
        let v = run(dir.path(), &script(guard()), mode);
        assert_eq!(v["checks"]["swapped"], json!(true), "{mode}: {v}");
        // `durable`: no languages, without asking the main process.
        assert_eq!(v["results"]["durable"], json!([]), "{mode}: {v}");
        assert_eq!(v["results"]["durableAgain"], json!([]), "{mode}: {v}");
        // Other hosts: the app's own answer.
        assert_eq!(v["results"]["local"], json!(["typescript"]), "{mode}: {v}");
        assert_eq!(v["results"]["remote"], json!(["typescript"]), "{mode}: {v}");
        assert_eq!(asked(&v), ["local", "remote-ssh-config:box"], "{mode}: {v}");
        // One sign-in check per durable call, on the local host's client,
        // nothing else: no retries, no connection settings, no state.
        assert_eq!(
            kinds(&v),
            ["request", "lsp", "lsp", "request", "status"],
            "{mode}: {v}"
        );
        assert_eq!(
            v["calls"][0],
            json!(["request", "getAuthStatus", {"includeToken": false, "refreshToken": false}, {"priority": "critical", "timeoutMs": 3000}])
        );
        // The rest of `lsp` and the other services are the app's.
        assert_eq!(v["checks"]["status"], json!("ready"));
        assert_eq!(v["checks"]["sameLsp"], json!(true));
        assert_eq!(v["checks"]["sameRemoteConnections"], json!(true));
        assert_eq!(
            v["state"]["durable"],
            json!({"services": 1, "answered": 2, "passed": 0}),
            "{mode}: {v}"
        );
        assert_eq!(v["state"]["predictions"]["services"], json!(0));
    }
}

#[test]
fn other_sign_ins_keep_the_apps_answer() {
    if node().is_none() {
        eprintln!("node not found: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // The official sign-in, a personal access token the app reports (a
    // launch with one gets no script, see below) and no answer at all.
    for mode in ["chatgpt", "pat", "unknown"] {
        let v = run(dir.path(), &script(guard()), mode);
        assert_eq!(
            v["results"]["durable"],
            json!(["typescript"]),
            "{mode}: {v}"
        );
        assert_eq!(
            asked(&v),
            ["durable", "local", "remote-ssh-config:box", "durable"],
            "{mode}: {v}"
        );
        assert!(!kinds(&v).contains(&"setAutoConnect"), "{mode}: {v}");
        assert_eq!(
            v["state"]["durable"],
            json!({"services": 1, "answered": 0, "passed": 2}),
            "{mode}: {v}"
        );
    }
}

#[test]
fn without_the_guard_the_services_are_the_apps() {
    if node().is_none() {
        eprintln!("node not found: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // A personal access token (the launch wants nothing) and a renderer
    // without the loop (26.1201 and later): the hook returns the app's own
    // services and never asks for the sign-in.
    let no_loop = Plan {
        version: PLAN_VERSION,
        modules: Vec::new(),
        skipped: Default::default(),
        durable_languages_loop: false,
        feature_gates: Vec::new(),
    };
    for script in [
        script(PatchSets::for_launch(true, true, true)),
        document_script(&no_loop, guard()),
    ] {
        assert!(script.contains(r#""durableGuard":false"#));
        let v = run(dir.path(), &script, "apikey");
        assert_eq!(v["checks"]["swapped"], json!(false), "{v}");
        assert_eq!(v["results"]["durable"], json!(["typescript"]), "{v}");
        assert_eq!(kinds(&v), ["lsp", "lsp", "lsp", "lsp", "status"], "{v}");
        assert_eq!(
            v["state"]["durable"],
            json!({"services": 0, "answered": 0, "passed": 0})
        );
    }
}

#[test]
fn a_missing_client_or_service_or_a_failed_check_keeps_the_apps_answer() {
    if node().is_none() {
        eprintln!("node not found: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // No local client registered: nothing to ask, the app answers.
    let v = run(dir.path(), &script(guard()), "no-client");
    assert_eq!(v["results"]["durable"], json!(["typescript"]), "{v}");
    assert!(!kinds(&v).contains(&"request"), "{v}");
    // The client registers later: from then on the guard answers.
    let v = run(dir.path(), &script(guard()), "late-client");
    assert_eq!(v["results"]["beforeClient"], json!(["typescript"]), "{v}");
    assert_eq!(v["results"]["durable"], json!([]), "{v}");
    assert_eq!(
        v["state"]["durable"],
        json!({"services": 1, "answered": 2, "passed": 1})
    );
    // The check fails (the local app-server is starting): one attempt per
    // call, then the app's own answer.
    let v = run(dir.path(), &script(guard()), "auth-fails");
    assert_eq!(v["results"]["durable"], json!(["typescript"]), "{v}");
    assert_eq!(
        kinds(&v),
        ["request", "lsp", "lsp", "lsp", "request", "lsp", "status"],
        "{v}"
    );
    // A window without `lsp`: nothing to put in front of.
    let v = run(dir.path(), &script(guard()), "no-lsp");
    assert_eq!(v["results"]["lsp"], json!("missing"), "{v}");
    assert!(v["calls"].as_array().unwrap().is_empty(), "{v}");
    // The durable host's own client never carries the check.
    for mode in ["apikey", "chatgpt", "late-client", "auth-fails"] {
        let v = run(dir.path(), &script(guard()), mode);
        assert!(!kinds(&v).contains(&"durable-request"), "{mode}: {v}");
        assert!(!kinds(&v).contains(&"setAutoConnect"), "{mode}: {v}");
        assert!(!kinds(&v).contains(&"getState"), "{mode}: {v}");
    }
}

#[test]
fn the_guard_and_the_predictions_share_the_services() {
    if node().is_none() {
        eprintln!("node not found: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let v = run(
        dir.path(),
        &script(PatchSets::for_launch(false, true, false)),
        "apikey,predictions",
    );
    assert_eq!(v["checks"]["predictionsOn"], json!(true), "{v}");
    assert_eq!(v["results"]["durable"], json!([]), "{v}");
    assert_eq!(v["state"]["predictions"]["services"], json!(1));
    assert_eq!(v["state"]["durable"]["services"], json!(1));
}

/// The language and features hooks against a stubbed Statsig client: its
/// `getFeatureGate` asks `overrideAdapter` as the SDK does (reason
/// `NoValues` without values from the service). `mode` picks the user's
/// sign-in method (`apikey` by default), the values (`values`: the service
/// sent some; `cached`: it answered without these gates) and an override
/// adapter of the app's own (`their-adapter`).
const STATSIG_HARNESS: &str = r#"
import fs from "node:fs";
const [mode, file] = process.argv.slice(2);
const has = (flag) => mode.split(",").includes(flag);
globalThis.location = { href: "app://-/index.html" };
(0, eval)(fs.readFileSync(file, "utf8"));
const hook = globalThis.__superbaSpeedMenu;
const method = has("chatgpt") ? "chatgpt" : has("pat") ? "personalAccessToken" : has("no-method") ? undefined : "apikey";
class StatsigClient {
  constructor(user, values) {
    this._user = user;
    this.values = values;
    this.overrideAdapter = has("their-adapter")
      ? {
          getGateOverride: (g) => (g.name === "1" ? { ...g, value: true, details: { reason: "LocalOverride" } } : null),
          getLayerOverride: () => "theirs",
        }
      : null;
  }
  getContext() { return { user: JSON.parse(JSON.stringify(this._user)) }; }
  getFeatureGate(name, options) {
    const v = this.values;
    const reason = v == null ? "NoValues" : name in v ? "Network:Recognized" : "Network:Unrecognized";
    const gate = { name, value: v?.[name] === true, ruleID: "", details: { reason } };
    return this.overrideAdapter?.getGateOverride?.(gate, this._user, options) ?? gate;
  }
}
const out = {};
out.before = [hook.i18n(), hook.locale() ?? null];
const user = { userID: "u", custom: method === undefined ? {} : { auth_method: method } };
const values = has("values") ? { "410262010": false, "1506311413": true } : has("cached") ? {} : null;
const client = new StatsigClient(user, values);
const returned = hook.statsig(client);
out.same = returned === client;
const gates = ["410262010", "1892382740", "410065390", "1506311413", "3693343337", "1186680773", "4290031608", "1"];
out.gates = Object.fromEntries(gates.map((g) => {
  const r = returned.getFeatureGate(g, { disableExposureLog: true });
  return [g, [r.value, r.details.reason]];
}));
out.after = [hook.i18n(), hook.locale() ?? null];
out.adapter = returned.overrideAdapter == null ? null : typeof returned.overrideAdapter.getGateOverride;
out.layer = returned.overrideAdapter?.getLayerOverride?.() ?? null;
out.state = { language: hook.state.language, statsig: hook.state.statsig };
console.log(JSON.stringify(out));
"#;

/// The script for a renderer whose provider and Statsig factory are planned
/// (placeholder factories; the stub window never registers them).
fn statsig_script(language: superba_core::LaunchLanguage, features: bool) -> String {
    use superba_appctl::speedmenu::{GateKind, PatchedModule};
    let module = |id: &str, gate: GateKind| PatchedModule {
        key: id.into(),
        id: id.into(),
        original_len: 1,
        original_fnv: 1,
        source: format!("{id}(e,t,n){{}}"),
        gates: vec![gate],
    };
    let plan = Plan {
        version: PLAN_VERSION,
        modules: vec![
            module("HHvo", GateKind::Language),
            module("L5D4", GateKind::StatsigClient),
        ],
        skipped: Default::default(),
        durable_languages_loop: false,
        feature_gates: [
            "410262010",
            "1892382740",
            "410065390",
            "1506311413",
            "3693343337",
            "1186680773",
        ]
        .map(String::from)
        .to_vec(),
    };
    let options = superba_core::LaunchOptions {
        language,
        features,
        ..Default::default()
    };
    document_script(&plan, PatchSets::of_launch(&options, false))
}

fn run_statsig(dir: &Path, script: &str, mode: &str) -> Value {
    let harness = dir.join("statsig.mjs");
    std::fs::write(&harness, STATSIG_HARNESS).unwrap();
    let file = dir.join("hook.js");
    std::fs::write(&file, script).unwrap();
    let out = Command::new("node")
        .arg(&harness)
        .arg(mode)
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{mode}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{mode}: {e}: {}", String::from_utf8_lossy(&out.stdout)))
}

const FILLED: &str = "Superba:Recognized";

#[test]
fn an_api_key_session_without_values_gets_the_listed_gates_and_the_language() {
    if node().is_none() {
        eprintln!("node not found: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let zh = superba_core::LaunchLanguage::Locale(superba_core::Locale::ZhCn);
    let v = run_statsig(dir.path(), &statsig_script(zh, true), "apikey");
    // Nothing before the app's client exists.
    assert_eq!(v["before"], json!([false, null]), "{v}");
    assert_eq!(v["same"], json!(true));
    for gate in [
        "410262010",
        "1892382740",
        "410065390",
        "1506311413",
        "3693343337",
        "1186680773",
    ] {
        assert_eq!(v["gates"][gate], json!([true, FILLED]), "{gate}: {v}");
    }
    // Gates not listed keep the client's answer.
    assert_eq!(v["gates"]["4290031608"], json!([false, "NoValues"]), "{v}");
    assert_eq!(v["gates"]["1"], json!([false, "NoValues"]), "{v}");
    assert_eq!(v["after"], json!([true, "zh-CN"]), "{v}");
    assert_eq!(v["state"]["statsig"]["clients"], json!(1));
    assert_eq!(v["state"]["statsig"]["filled"]["410262010"], json!(1));
    assert_eq!(v["state"]["language"]["locale"], json!("zh-CN"));
    // English, and the app's own pick.
    let en = superba_core::LaunchLanguage::Locale(superba_core::Locale::En);
    let v = run_statsig(dir.path(), &statsig_script(en, true), "apikey");
    assert_eq!(v["after"], json!([true, "en-US"]), "{v}");
    let detect = superba_core::LaunchLanguage::Detect;
    let v = run_statsig(dir.path(), &statsig_script(detect, true), "apikey");
    assert_eq!(v["after"], json!([true, null]), "{v}");
}

#[test]
fn values_the_service_sent_stand() {
    if node().is_none() {
        eprintln!("node not found: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let detect = superba_core::LaunchLanguage::Detect;
    let v = run_statsig(dir.path(), &statsig_script(detect, true), "apikey,values");
    // Off and on as sent; gates it does not know stay off.
    assert_eq!(
        v["gates"]["410262010"],
        json!([false, "Network:Recognized"]),
        "{v}"
    );
    assert_eq!(
        v["gates"]["1506311413"],
        json!([true, "Network:Recognized"]),
        "{v}"
    );
    assert_eq!(
        v["gates"]["410065390"],
        json!([false, "Network:Unrecognized"]),
        "{v}"
    );
    let v = run_statsig(dir.path(), &statsig_script(detect, true), "apikey,cached");
    assert_eq!(
        v["gates"]["410262010"],
        json!([false, "Network:Unrecognized"]),
        "{v}"
    );
    assert_eq!(v["state"]["statsig"]["filled"], json!({}), "{v}");
    // The app's own override comes first; the rest of its adapter is kept.
    let v = run_statsig(
        dir.path(),
        &statsig_script(detect, true),
        "apikey,their-adapter",
    );
    assert_eq!(v["gates"]["1"], json!([true, "LocalOverride"]), "{v}");
    assert_eq!(v["gates"]["410262010"], json!([true, FILLED]), "{v}");
    assert_eq!(v["layer"], json!("theirs"), "{v}");
}

#[test]
fn other_sign_ins_and_settings_keep_the_apps_flags_and_language() {
    if node().is_none() {
        eprintln!("node not found: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let zh = superba_core::LaunchLanguage::Locale(superba_core::Locale::ZhCn);
    // The official sign-in, a personal access token and a user without a
    // sign-in method yet.
    for mode in ["chatgpt", "pat", "no-method"] {
        let v = run_statsig(dir.path(), &statsig_script(zh, true), mode);
        assert_eq!(
            v["gates"]["410262010"],
            json!([false, "NoValues"]),
            "{mode}: {v}"
        );
        assert_eq!(v["after"], json!([false, null]), "{mode}: {v}");
        assert_eq!(v["state"]["statsig"]["filled"], json!({}), "{mode}: {v}");
    }
    // The language without the features: no override on the client.
    let v = run_statsig(dir.path(), &statsig_script(zh, false), "apikey");
    assert_eq!(v["adapter"], json!(null), "{v}");
    assert_eq!(v["gates"]["410262010"], json!([false, "NoValues"]), "{v}");
    assert_eq!(v["after"], json!([true, "zh-CN"]), "{v}");
    // The features without the language.
    let unchanged = superba_core::LaunchLanguage::Unchanged;
    let v = run_statsig(dir.path(), &statsig_script(unchanged, true), "apikey");
    assert_eq!(v["after"], json!([false, null]), "{v}");
    assert_eq!(v["gates"]["410262010"], json!([true, FILLED]), "{v}");
    // Neither (the hook still exists for the other sets).
    let v = run_statsig(dir.path(), &statsig_script(unchanged, false), "apikey");
    assert_eq!(v["adapter"], json!(null), "{v}");
    assert_eq!(v["after"], json!([false, null]), "{v}");
}

/// Modules of the 26.1212 renderer as they ship (`tests/fixtures/`).
macro_rules! r1212 {
    ($file:literal) => {
        include_str!(concat!("fixtures/renderer-26.1212/", $file)).trim_end()
    };
}

/// Modules of the 26.1215 renderer (`tests/fixtures/`).
macro_rules! r1215 {
    ($file:literal) => {
        include_str!(concat!("fixtures/renderer-26.1215/", $file)).trim_end()
    };
}

/// The patched 26.1212 modules in a stubbed window: the runtime assigns the
/// shipped factories to its table (`table[id] = factory`), as the entry
/// chunk does, and runs them with stubbed imports. `mode` is the sign-in
/// method of every host. Exercise the composer (`ipV4.B`), per-model speed
/// (`laKk.r`), requirements (`G4w3.q`), queued submissions (`IVI3`) and the
/// start-up that stores app services (`ay3C.K`). The 26.1215 composer hook
/// runs in it too (its imports `tB0X` and `kwco` are stubbed as well).
const HARNESS_1212: &str = r#"
import fs from "node:fs";
const [mode, file, shippedFile] = process.argv.slice(2);
globalThis.location = { href: "app://-/index.html", origin: "app://-" };
globalThis.window = globalThis;
const posted = [];
globalThis.postMessage = (m) => { posted.push(m.type); };
(0, eval)(fs.readFileSync(file, "utf8"));
const hook = globalThis.__superbaSpeedMenu;
const shipped = (0, eval)("({" + fs.readFileSync(shippedFile, "utf8") + "})");
const table = {};
for (const id of Object.keys(shipped)) table[id] = shipped[id];
const discovered = "remote-ssh-discovered:dev%20box";
const managed = "remote-ssh-codex-managed:11111111-2222-4333-8444-555555555555";
const signIn = { local: mode, "remote-ssh-config:box": mode, [discovered]: mode, [managed]: mode };
let requirements = { fast: true, ultrafast: false };
const sentinel = Symbol.for("react.memo_cache_sentinel");
const filtered = [];
let stored = null;
const appServices = {
  cumberbatch: { isEnabledByRemoteConfig: async () => false, requestUserMessagePrediction: async () => null },
  lsp: { configuredLanguageIds: async () => [] },
};
const stubs = {
  k0sT: { c: (n) => new Array(n).fill(sentinel) },
  tB0X: { c: (n) => new Array(n).fill(sentinel) },
  fo2r: { y: () => "local", _: () => ({ data: requirements, isPending: false, isLoadingError: false, error: null, refetch() {} }) },
  eWgO: { W: (x) => x, D: (model, tier) => tier, u: (tier, req) => req?.[tier] === true },
  Biv6: { D: "default-host" },
  h6fL: { t: (host) => ({ authMethod: signIn[host] ?? null, isLoading: false }) },
  B81s: { b: "requirements", G: async () => requirements },
  mGK9: { s: async (_, host) => signIn[host] },
  kwco: { b: "requirements" },
  Wuyk: { k: () => false },
  RqCy: { T: (scope, family) => ({ family }) },
  N2rm: { i: "local" },
  V40u: { K: () => null },
  w0gB: { b: "account", B: () => null },
  CWeU: { t: "t", h: "h", E: "E" },
  OWtl: { u: "scope" },
  kpIY: { T: () => ({}), E() {} },
  l2g8: { x: (v) => v },
  ZG9f: { a: () => ({ telemetry: Promise.resolve(null), onRpcBroken() {}, services: Promise.resolve(appServices) }) },
  oDTV: { M: (s, family) => { filtered.push(family); return s; } },
  x0tJ: { V() {} },
  GaA7: { setAppHost() {}, setAppServices(s) { stored = s; } },
};
const cache = {};
const req = (id) => {
  if (cache[id]) return cache[id].exports;
  if (!Object.prototype.hasOwnProperty.call(table, id)) return stubs[id] ?? {};
  const module = (cache[id] = { id, exports: {} });
  table[id].call(module.exports, module, module.exports, req);
  return module.exports;
};
req.d = (exports, getters, values) => {
  for (const [k, g] of Object.entries(getters ?? {})) Object.defineProperty(exports, k, { get: g, enumerable: true });
  for (const [k, v] of Object.entries(values ?? {})) Object.defineProperty(exports, k, { value: v, enumerable: true });
};
req.r = () => {};
const families = new Map();
const scope = {
  get(token, arg) {
    if (token?.family) {
      const key = JSON.stringify(arg);
      if (!families.has(key)) families.set(key, token.family(arg));
      return families.get(key);
    }
    return token === "requirements" ? { isLoading: false, data: requirements } : null;
  },
  query: { getOrFetch: async () => requirements, setData() {} },
};
const remembered = (host) => {
  const auth = { authMethod: signIn[host], isLoading: false, userId: "u1" };
  return req("laKk").r(scope, auth, host, null, { model: "gpt-x" }, { get: () => "fast" })?.tier ?? null;
};
const out = { swapped: Object.keys(shipped).filter((id) => table[id] !== shipped[id]), access: {}, speed: {} };
for (const host of Object.keys(signIn)) {
  out.access[host] = req("ipV4").B({ hostId: host }).serviceTierAccess;
  out.speed[host] = remembered(host);
}
// The queue fixture omits the interactive-preparation helper and tier decoders.
globalThis.uy = { X: () => false };
globalThis.sj = { W: (value) => value, E: (_, tier) => tier };
globalThis.sR = { Y: (config) => config };
const managerFor = (host) => ({
  getHostId: () => host,
  getAccount: async () => ({ account: { type: signIn[host] } }),
});
const queued = (host, executionHostId, copilot = false) => {
  const runtime = { isUsingCopilotInference: async () => copilot };
  const prepare = req("IVI3").y.prepare(managerFor(host), { runtime });
  return prepare("thread", { context: {}, submissionOptions: { executionHostId, serviceTier: "priority" } });
};
// Without submission options the queue reads the host's saved tier.
const queuedWithSavedTier = (host) => {
  const manager = {
    ...managerFor(host),
    getConversation: () => null,
    getThreadModelProvider: () => "openai",
    requestClient: {
      async sendRequest(method) {
        if (method === "configRequirements/read") return requirements;
        if (method === "config/read") return { config: { service_tier: "priority" } };
        throw new Error("unexpected queue request " + method);
      },
    },
    logger: { error(message) { throw new Error(message); } },
  };
  const runtime = { isUsingCopilotInference: async () => false };
  const queue = req("IVI3");
  const saved = queue.x(manager, { runtime }, () => {});
  const prepare = queue.y.prepare(manager, { runtime }, (id) => saved.readServiceTier(id));
  return prepare("thread", { context: {} });
};
out.ssh = {};
for (const host of [discovered, managed]) {
  out.ssh[host] = {
    access: out.access[host], remembered: out.speed[host],
    requirements: await req("G4w3").q(scope, host), queued: await queued(host, host),
    saved: await queuedWithSavedTier(host),
  };
}
out.queue = {
  local: await queued("local"), implicitHost: await queued(discovered),
  savedLocal: await queuedWithSavedTier("local"),
  savedUnknown: await queuedWithSavedTier("remote-ssh-config:box"),
  otherSsh: await queued(discovered, managed), toSsh: await queued("local", managed),
  toLocal: await queued(managed, "local"), copilot: await queued(managed, managed, true),
};
// A saved choice must not override a host that disables Fast.
requirements = { fast: false, ultrafast: false };
out.restricted = {
  access: req("ipV4").B({ hostId: discovered }).serviceTierAccess,
  remembered: remembered(discovered),
};
out.unrelated = ["remote-wsl:box", "remote-control:device", "durable", "chatgpt:account:user",
  "remote-ssh-discovered:", "remote-ssh-codex-managed:", "remote-ssh-discovered:bad id",
  "remote-ssh-discovered:a:b", "ssh:" + discovered, null, 42]
  .filter(host => hook.allow(host, mode));
await req("ay3C").K();
out.services = {
  swapped: stored !== appServices,
  predictions: await stored.cumberbatch.isEnabledByRemoteConfig(),
  sameLsp: stored.lsp === appServices.lsp,
  filtered,
  posted,
};
out.state = { patched: hook.state.patched, mismatched: hook.state.mismatched, predictions: hook.state.predictions.services };
console.log(JSON.stringify(out));
process.exit(0);
"#;

/// The script of a 26.1212 renderer planned from its modules (the speed
/// menu and predictions), and the shipped factories the harness registers;
/// `composer` is the composer hook's module (`ipV4`, 26.1212 or 26.1215).
fn script_1212(composer_hook: &str) -> (String, String) {
    use superba_appctl::speedmenu::plan::{GateKind, plan_from_chunks};
    let chunk = |modules: &[&str]| {
        format!(
            "export const __rspack_esm_ids=[1];export const __webpack_modules__={{{}}};",
            modules.join(",")
        )
    };
    let main = chunk(&[r1212!("IVI3.cut.js"), r1212!("x2vX.cut.js")]);
    let composer = chunk(&[composer_hook, r1212!("laKk.js")]);
    let start = chunk(&[r1212!("ay3C.js"), r1212!("G4w3.js")]);
    let plan = plan_from_chunks([
        ("webview/assets/async/785732.js", main.as_str()),
        ("webview/assets/async/4635.js", composer.as_str()),
        ("webview/assets/async/566582.js", start.as_str()),
    ])
    .unwrap();
    for gate in [
        GateKind::UiAccess,
        GateKind::ModelSpeed,
        GateKind::Requirements,
        GateKind::QueueDefault,
        GateKind::QueueExplicit,
        GateKind::PredictionServices,
    ] {
        assert!(plan.patches(gate), "{gate:?}: {:?}", plan.skipped);
    }
    let sets = PatchSets::for_launch(true, true, false);
    let shipped = [
        composer_hook,
        r1212!("laKk.js"),
        r1212!("ay3C.js"),
        r1212!("G4w3.js"),
        r1212!("IVI3.cut.js"),
    ]
    .join(",");
    (document_script(&plan, sets), shipped)
}

fn run_1212(dir: &Path, mode: &str) -> Value {
    run_renderer(dir, mode, r1212!("ipV4.js"))
}

fn run_renderer(dir: &Path, mode: &str, composer_hook: &str) -> Value {
    let (script, shipped) = script_1212(composer_hook);
    let harness = dir.join("harness-1212.mjs");
    std::fs::write(&harness, HARNESS_1212).unwrap();
    let file = dir.join("hook.js");
    std::fs::write(&file, script).unwrap();
    let modules = dir.join("shipped.js");
    std::fs::write(&modules, shipped).unwrap();
    let out = Command::new("node")
        .arg(&harness)
        .arg(mode)
        .arg(&file)
        .arg(&modules)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{mode}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{mode}: {e}: {}", String::from_utf8_lossy(&out.stdout)))
}

#[test]
fn ssh_api_keys_respect_host_speed_choices_and_queued_tiers() {
    if node().is_none() {
        eprintln!("node not found: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let access = json!({"fast": true, "ultrafast": false});
    for composer in [r1212!("ipV4.js"), r1215!("ipV4.js")] {
        for mode in ["apikey", "apiKey"] {
            let v = run_renderer(dir.path(), mode, composer);
            let hosts = v["ssh"].as_object().unwrap();
            assert_eq!(hosts.len(), 2);
            for (host, result) in hosts {
                assert_eq!(result["access"], access, "{host}: {v}");
                assert_eq!(result["requirements"], access, "{host}: {v}");
                assert_eq!(result["remembered"], "fast", "{host}: {v}");
                assert_eq!(result["saved"], "priority", "{host}: {v}");
                assert_eq!(result["queued"], "priority", "{host}: {v}");
            }
            assert_eq!(
                v["queue"],
                json!({
                    "local": "priority", "implicitHost": "priority",
                    "savedLocal": "priority", "savedUnknown": null,
                    "otherSsh": null, "toSsh": null, "toLocal": null, "copilot": null
                }),
                "{v}"
            );
            assert_eq!(
                v["restricted"],
                json!({"access": {"fast": false, "ultrafast": false}, "remembered": null}),
                "{v}"
            );
            assert_eq!(v["unrelated"], json!([]), "{v}");
        }
        let v = run_renderer(dir.path(), "unknown", composer);
        for result in v["ssh"].as_object().unwrap().values() {
            assert!(
                result.as_object().unwrap().values().all(Value::is_null),
                "{v}"
            );
        }
    }
}

#[test]
fn the_1212_modules_run_patched() {
    if node().is_none() {
        eprintln!("node not found: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    const LOCAL: &str = "local";
    const REMOTE: &str = "remote-ssh-config:box";
    for mode in ["apikey", "apiKey", "chatgpt"] {
        let v = run_1212(dir.path(), mode);
        // Every shipped factory was swapped for its patched copy.
        assert_eq!(
            v["swapped"],
            json!(["ipV4", "laKk", "ay3C", "G4w3", "IVI3"]),
            "{mode}: {v}"
        );
        assert_eq!(
            v["state"]["patched"],
            json!({"ipV4": 1, "laKk": 1, "ay3C": 1, "G4w3": 1, "IVI3": 1}),
            "{mode}: {v}"
        );
        assert_eq!(v["state"]["mismatched"], json!({}), "{mode}: {v}");
        // The speed menu and the speed remembered for a model: the local
        // host with an API key like a ChatGPT sign-in.
        assert_eq!(
            v["access"][LOCAL],
            json!({"fast": true, "ultrafast": false}),
            "{mode}: {v}"
        );
        assert_eq!(v["speed"][LOCAL], json!("fast"), "{mode}: {v}");
        // The services the start-up stored: the app's, after its filter, with
        // Superba's prediction service in front of `cumberbatch` only.
        assert_eq!(
            v["services"],
            json!({"swapped": true, "predictions": true, "sameLsp": true, "filtered": ["public"], "posted": ["connect-app-host"]}),
            "{mode}: {v}"
        );
        assert_eq!(v["state"]["predictions"], json!(1), "{mode}: {v}");
    }
    // An unrecognized host ID keeps the app's own answer for an API key.
    let v = run_1212(dir.path(), "apikey");
    assert_eq!(v["access"][REMOTE], json!(null), "{v}");
    assert_eq!(v["speed"][REMOTE], json!(null), "{v}");
    let v = run_1212(dir.path(), "chatgpt");
    assert_eq!(
        v["access"][REMOTE],
        json!({"fast": true, "ultrafast": false}),
        "{v}"
    );
    assert_eq!(v["speed"][REMOTE], json!("fast"), "{v}");
}

#[test]
fn the_1215_composer_hook_runs_patched() {
    if node().is_none() {
        eprintln!("node not found: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    const LOCAL: &str = "local";
    const REMOTE: &str = "remote-ssh-config:box";
    let fast = json!({"fast": true, "ultrafast": false});
    for mode in ["apikey", "apiKey", "chatgpt"] {
        let v = run_renderer(dir.path(), mode, r1215!("ipV4.js"));
        assert_eq!(
            v["swapped"],
            json!(["ipV4", "laKk", "ay3C", "G4w3", "IVI3"]),
            "{mode}: {v}"
        );
        assert_eq!(v["state"]["patched"]["ipV4"], json!(1), "{mode}: {v}");
        assert_eq!(v["state"]["mismatched"], json!({}), "{mode}: {v}");
        // The speed menu on the local host: an API key like a ChatGPT
        // sign-in.
        assert_eq!(v["access"][LOCAL], fast, "{mode}: {v}");
    }
    // An unrecognized host ID keeps the app's own answer.
    let v = run_renderer(dir.path(), "apikey", r1215!("ipV4.js"));
    assert_eq!(v["access"][REMOTE], json!(null), "{v}");
    let v = run_renderer(dir.path(), "chatgpt", r1215!("ipV4.js"));
    assert_eq!(v["access"][REMOTE], fast, "{v}");
}
