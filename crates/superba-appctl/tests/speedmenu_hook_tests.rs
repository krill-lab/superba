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
