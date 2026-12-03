//! Make the app's window read the configuration again after a hot restart.
//!
//! ChatGPT 26.1123 caches what its Codex core reports about the configuration
//! (`config/read`) in the window's query cache for five minutes. A hot restart
//! replaces the core but not the window, so new threads kept the model,
//! reasoning effort and service tier of before the switch until that time
//! passed. The queries involved start with:
//! - `"config"`: the effective configuration (`["config", "effective", host,
//!   cwd]`, `["config", "read-response", ...]`, ...);
//! - `"user-saved-config"`: the model, reasoning effort and service tier the
//!   composer starts a new thread with (it reads them from there, not from
//!   `"config"`);
//! - `"models"`: the model list the composer checks that model against.
//!
//! Superba makes the window fetch them again once the new core runs, with the
//! cache's own `invalidateQueries`, for every one of them, also those not on
//! screen (`refetchType: "all"`): queries without observers are read from the
//! cache even when stale, so marking them stale alone is not enough. (The app
//! does the same for `"config"` and `"user-saved-config"` when the user picks
//! a speed.)
//!
//! The new core answers some seconds after its process starts; a fetch before
//! that fails and leaves the old values. So the script fetches again every
//! second until every `"user-saved-config"` query holds an answer fetched after
//! the call (at most [`WAIT_MS`]), and the switch returns only then: a new
//! thread started right after it gets the new model. A few more passes run in
//! the page on their own afterwards, for the queries a slow core answered late.
//! Nothing happens when the window has no such cache.

use std::time::Duration;

/// First elements of the query keys fetched again.
pub const QUERY_KEYS: [&str; 3] = ["config", "user-saved-config", "models"];

/// How long the script waits for the new core's answers, in milliseconds.
pub const WAIT_MS: u64 = 25_000;

/// Milliseconds between two fetches while waiting.
pub const RETRY_MS: u64 = 1_000;

/// Milliseconds after the wait at which the queries are fetched once more.
pub const LATER_MS: [u64; 2] = [5_000, 20_000];

/// The time the evaluation may take: the wait and some slack.
pub fn timeout() -> Duration {
    Duration::from_millis(WAIT_MS + 5_000)
}

/// The script that fetches the configuration queries again. It evaluates to
/// a promise of `"fresh after <ms> ms"`, `"not fresh after <ms> ms"` or
/// `"no query cache"`.
///
/// The cache is found by its provider's props: an object with
/// `invalidateQueries` and `getQueryCache` (the `client` of
/// `QueryClientProvider`).
pub fn refresh_js() -> String {
    let later = LATER_MS
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let keys = QUERY_KEYS
        .iter()
        .map(|k| format!("\"{k}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        r#"(async () => {{
  const isClient = (c) => c && typeof c.invalidateQueries === "function" && typeof c.getQueryCache === "function";
  const clients = () => {{
    const root = document.getElementById("root");
    const k = root && Object.keys(root).find((k) => k.startsWith("__reactContainer$"));
    if (!k) return [];
    const found = [], stack = [root[k]];
    for (let n = 0; stack.length > 0 && n < 200000; n += 1) {{
      const f = stack.pop();
      if (!f) continue;
      const p = f.memoizedProps;
      if (p && isClient(p.client) && !found.includes(p.client)) found.push(p.client);
      if (f.sibling) stack.push(f.sibling);
      if (f.child) stack.push(f.child);
    }}
    return found;
  }};
  const keys = [{keys}];
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const pass = (bound) => {{
    const all = [];
    try {{
      clients().forEach((c) => keys.forEach((key) => {{
        try {{ all.push(Promise.resolve(c.invalidateQueries({{ queryKey: [key], refetchType: "all" }})).catch(() => {{}})); }} catch (e) {{}}
      }}));
    }} catch (e) {{}}
    return Promise.race([Promise.allSettled(all), sleep(bound)]);
  }};
  const fresh = (since) => {{
    const qs = clients().flatMap((c) => c.getQueryCache().findAll({{ queryKey: ["user-saved-config"] }}));
    return qs.every((q) => q.state.status === "success" && q.state.dataUpdatedAt >= since);
  }};
  if (clients().length === 0) return "no query cache";
  const start = Date.now();
  let ok = false;
  while (Date.now() - start < {wait}) {{
    const since = Date.now();
    await pass({retry} * 4);
    if (fresh(since)) {{ ok = true; break; }}
    await sleep({retry});
  }}
  [{later}].forEach((ms) => setTimeout(() => pass(10000), ms));
  return (ok ? "fresh after " : "not fresh after ") + (Date.now() - start) + " ms";
}})()"#,
        wait = WAIT_MS,
        retry = RETRY_MS,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_refetches_only_the_configuration_queries() {
        let js = refresh_js();
        assert!(
            js.contains(r#"const keys = ["config", "user-saved-config", "models"];"#),
            "{js}"
        );
        assert!(
            js.contains(r#"invalidateQueries({ queryKey: [key], refetchType: "all" })"#),
            "{js}"
        );
        assert!(js.contains(r#"typeof c.getQueryCache === "function""#));
        assert!(!js.contains("removeQueries"));
    }

    #[test]
    fn script_waits_until_the_new_values_are_read() {
        let js = refresh_js();
        assert!(js.starts_with("(async () => {"), "{js}");
        assert!(js.contains("while (Date.now() - start < 25000)"), "{js}");
        assert!(js.contains(r#"findAll({ queryKey: ["user-saved-config"] })"#));
        assert!(js.contains("q.state.dataUpdatedAt >= since"));
        assert!(js.contains("[5000, 20000].forEach"));
        assert!(timeout() > Duration::from_millis(WAIT_MS));
    }

    #[test]
    fn braces_are_balanced() {
        let js = refresh_js();
        assert_eq!(js.matches('{').count(), js.matches('}').count(), "{js}");
        assert_eq!(js.matches('(').count(), js.matches(')').count(), "{js}");
        assert_eq!(js.matches('[').count(), js.matches(']').count(), "{js}");
    }
}
