#![allow(missing_docs)]
//! The hot-restart and quit scripts run in Node against a stubbed window:
//! the message route of ChatGPT up to 26.1204, the app-services route of
//! 26.1209 (`appServerLifecycle.restart`, `desktopApplication.quit`) and
//! every refusal. Skipped when `node` is not on PATH.

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};
use superba_appctl::quit::quit_app_js;
use superba_core::codex::hot_restart_js;

/// The stubbed window: `electronBridge.sendMessageFromView` answers as the
/// mode says, and the page's module script is a `data:` module exporting a
/// Rspack-like `__webpack_require__` whose cache holds the app services.
const HARNESS: &str = r#"
import fs from "node:fs";
const [mode, file] = process.argv.slice(2);
const has = (flag) => mode.split(",").includes(flag);
const calls = [];
const services = {
  appServerLifecycle: {
    restart: async (host, options) => {
      calls.push(["restart", host, options]);
      if (has("lifecycle-fails")) throw new Error("no connection for " + host);
    },
  },
};
if (!has("no-quit")) {
  services.desktopApplication = {
    quit: async (options) => {
      calls.push(["quit", options]);
      if (has("quit-fails")) throw new TypeError("quit is not a function");
    },
  };
}
const req = () => { throw new Error("no module is required"); };
req.c = { a1: { exports: { other: 1 } }, b2: { exports: null } };
if (!has("no-services")) {
  req.c.Zz9 = { exports: Object.defineProperty({}, "appServices", { get: () => services, enumerable: true }) };
}
globalThis.__req = req;
const bridge = {
  sendMessageFromView(message) {
    calls.push(["message", message]);
    if (has("not-implemented")) {
      return Promise.reject(new Error(`Error invoking remote method 'codex_desktop:message-from-view': Error: "${message.type}" is not implemented in Electron.`));
    }
    if (has("refused")) return Promise.reject(new Error("no connection for host"));
    if (has("pending")) return new Promise(() => {});
    return Promise.resolve();
  },
};
globalThis.window = has("no-bridge") ? {} : { electronBridge: bridge };
const entry = "data:text/javascript," + encodeURIComponent("export const __webpack_require__ = globalThis.__req;");
globalThis.document = { querySelectorAll: () => [{ src: "data:text/javascript,export%20const%20x%20%3D%201%3B" }, { src: entry }] };
let result;
try {
  result = await (0, eval)(fs.readFileSync(file, "utf8"));
} catch (e) {
  result = { error: String(e && e.message) };
}
// Let what the page does after the script returned (a fallback) happen.
await new Promise((r) => setTimeout(r, 50));
console.log(JSON.stringify({ result, calls }));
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

fn run(dir: &Path, script: &str, mode: &str) -> Value {
    let harness = dir.join("harness.mjs");
    std::fs::write(&harness, HARNESS).unwrap();
    let file = dir.join("script.js");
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

fn kinds(v: &Value) -> Vec<&str> {
    v["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c[0].as_str().unwrap())
        .collect()
}

#[test]
fn the_restart_script_keeps_the_message_where_the_app_takes_it() {
    if node().is_none() {
        eprintln!("node not found: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // Up to ChatGPT 26.1204: the main process answers once the restart is
    // done, or later than the script waits; either way the message did it.
    for mode in ["ok", "pending"] {
        let v = run(dir.path(), &hot_restart_js("local", false), mode);
        assert_eq!(v["result"], json!("message"), "{mode}: {v}");
        assert_eq!(kinds(&v), ["message"], "{mode}: {v}");
        assert_eq!(
            v["calls"][0][1],
            json!({"type": "codex-app-server-restart", "hostId": "local", "intent": "restart"})
        );
    }
    // Another refusal of the message is an error, not a reason to try the
    // app services.
    let v = run(dir.path(), &hot_restart_js("local", false), "refused");
    assert_eq!(
        v["result"]["error"],
        json!("the app refused the restart message: no connection for host"),
        "{v}"
    );
    assert_eq!(kinds(&v), ["message"]);
    // No bridge: refused as before.
    let v = run(dir.path(), &hot_restart_js("local", false), "no-bridge");
    assert_eq!(v["result"], json!(false), "{v}");
    assert!(kinds(&v).is_empty());
}

#[test]
fn the_restart_script_uses_the_app_services_when_the_message_is_not_implemented() {
    if node().is_none() {
        eprintln!("node not found: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // ChatGPT 26.1209.
    let v = run(
        dir.path(),
        &hot_restart_js("local", false),
        "not-implemented",
    );
    assert_eq!(v["result"], json!("lifecycle"), "{v}");
    assert_eq!(kinds(&v), ["message", "restart"]);
    assert_eq!(
        v["calls"][1],
        json!(["restart", "local", {"intent": "restart", "killCodexProcess": false}])
    );
    // A remote host: its id and the kill flag go along.
    let v = run(
        dir.path(),
        &hot_restart_js("devbox-1", true),
        "not-implemented",
    );
    assert_eq!(v["result"], json!("lifecycle"), "{v}");
    assert_eq!(
        v["calls"][0][1],
        json!({"type": "codex-app-server-restart", "hostId": "devbox-1", "intent": "restart", "killCodexProcess": true})
    );
    assert_eq!(
        v["calls"][1],
        json!(["restart", "devbox-1", {"intent": "restart", "killCodexProcess": true}])
    );
    // The services' restart fails at once: an error (the caller falls back).
    let v = run(
        dir.path(),
        &hot_restart_js("local", false),
        "not-implemented,lifecycle-fails",
    );
    assert_eq!(
        v["result"]["error"],
        json!("the app's app-server lifecycle refused the restart: no connection for local"),
        "{v}"
    );
    // No app services in the window: an error, nothing restarted.
    let v = run(
        dir.path(),
        &hot_restart_js("local", false),
        "not-implemented,no-services",
    );
    assert!(
        v["result"]["error"]
            .as_str()
            .unwrap()
            .contains("lifecycle service was not found"),
        "{v}"
    );
    assert_eq!(kinds(&v), ["message"]);
}

#[test]
fn the_quit_script_prefers_the_app_services_and_falls_back_to_the_message() {
    if node().is_none() {
        eprintln!("node not found: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let js = quit_app_js();
    // ChatGPT 26.1209: `desktopApplication.quit({})`, no message.
    let v = run(dir.path(), &js, "ok");
    assert_eq!(v["result"], json!(true), "{v}");
    assert_eq!(v["calls"], json!([["quit", {}]]));
    // A build whose app services have no such call: the call fails after the
    // script returned, and the page sends the window's `quit-app` message.
    let v = run(dir.path(), &js, "quit-fails");
    assert_eq!(v["result"], json!(true), "{v}");
    assert_eq!(
        v["calls"],
        json!([["quit", {}], ["message", {"type": "quit-app"}]])
    );
    // Up to 26.1123 (no `desktopApplication`), or no app services: the
    // message at once.
    for mode in ["no-quit", "no-services"] {
        let v = run(dir.path(), &js, mode);
        assert_eq!(v["result"], json!(true), "{mode}: {v}");
        assert_eq!(
            v["calls"],
            json!([["message", {"type": "quit-app"}]]),
            "{mode}: {v}"
        );
    }
    // Neither: refused.
    let v = run(dir.path(), &js, "no-services,no-bridge");
    assert_eq!(v["result"], json!(false), "{v}");
}
