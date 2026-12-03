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
//! a speed.) The new core may still be starting, so the script repeats it a
//! few times over the next seconds (it runs in the page on its own; the caller
//! does not wait). Nothing happens when the window has no such cache.

/// First elements of the query keys fetched again.
pub const QUERY_KEYS: [&str; 3] = ["config", "user-saved-config", "models"];

/// Milliseconds after the call at which the queries are fetched again.
pub const PASSES_MS: [u64; 4] = [500, 3_000, 8_000, 20_000];

/// The script that fetches the configuration queries again; it evaluates at
/// once to `"scheduled"` or `"no query cache"`.
///
/// The cache is found by its provider's props: an object with
/// `invalidateQueries` and `getQueryCache` (the `client` of
/// `QueryClientProvider`).
pub fn refresh_js() -> String {
    let passes = PASSES_MS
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
        r#"(() => {{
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
  const first = clients();
  if (first.length === 0) return "no query cache";
  const pass = () => {{
    try {{
      clients().forEach((c) => keys.forEach((key) => {{
        try {{ Promise.resolve(c.invalidateQueries({{ queryKey: [key], refetchType: "all" }})).catch(() => {{}}); }} catch (e) {{}}
      }}));
    }} catch (e) {{}}
  }};
  [{passes}].forEach((ms) => setTimeout(pass, ms));
  return "scheduled";
}})()"#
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
        assert!(js.contains("[500, 3000, 8000, 20000]"));
        assert!(js.contains(r#"return "scheduled";"#));
        assert!(!js.contains("await "));
        assert!(!js.contains("removeQueries"));
    }

    #[test]
    fn braces_are_balanced() {
        let js = refresh_js();
        assert_eq!(js.matches('{').count(), js.matches('}').count(), "{js}");
        assert_eq!(js.matches('(').count(), js.matches(')').count(), "{js}");
        assert_eq!(js.matches('[').count(), js.matches(']').count(), "{js}");
    }
}
