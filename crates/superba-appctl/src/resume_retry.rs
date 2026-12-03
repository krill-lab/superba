//! Open the app's thread again when a hot restart left it "open in another
//! app".
//!
//! ChatGPT 26.1123 (bundled Codex 0.173) lets one app-server at a time write a
//! thread: the writer holds a lock file under `<CODEX_HOME>/thread-writer-locks`
//! while it has the thread loaded. The app's `codex-app-server-restart` IPC
//! stops the old app-server and starts the new one at once, without waiting for
//! the old one to exit; the old one needs about 2 s to shut down and release its
//! locks. When the window asks the new app-server to resume the open thread
//! before that, the resume fails with "thread … already has an active writer",
//! and the app shows "This is open in another app — Close it there to continue
//! here" in place of the composer. It does not try again by itself (9 of 16
//! Superba hot switches on Linux); the user has to click "Retry".
//!
//! Superba does what "Retry" does: a small script in the app's window watches
//! for that notice for a while after a hot restart and calls the notice's own
//! retry handler (at most [`MAX_RETRIES`] times, at least [`RETRY_GAP`] apart).
//! It runs in the page on its own, so the caller does not wait for it; a second
//! call extends the running watch. Nothing happens when the notice never shows
//! or the app has no such notice.

use std::time::Duration;

/// How long the watch runs after a hot restart.
pub const AFTER_RESTART: Duration = Duration::from_secs(60);
/// Retries per watch.
pub const MAX_RETRIES: u32 = 5;
/// Least time between the start of the watch or a retry and the next retry:
/// the old app-server needs about 2 s to exit and release its locks.
pub const RETRY_GAP: Duration = Duration::from_secs(3);

/// The script that starts (or extends) the watch for `window`; it evaluates to
/// `"started"` or `"extended"` at once.
///
/// The notice is found by its React props: the thread id it offers to branch
/// (`forkConversationId`), its retry handler (`onRetry`) and whether a resume
/// is running (`isResuming`).
pub fn watch_js(window: Duration) -> String {
    let ms = window.as_millis();
    let gap = RETRY_GAP.as_millis();
    format!(
        r#"(() => {{
  const w = window, until = Date.now() + {ms};
  const running = w.__superbaResumeRetry;
  if (running) {{
    running.until = Math.max(running.until, until);
    running.left = {MAX_RETRIES};
    running.last = Date.now();
    return "extended";
  }}
  const s = w.__superbaResumeRetry = {{ until, left: {MAX_RETRIES}, last: Date.now() }};
  const notices = () => {{
    const root = document.getElementById("root");
    const k = root && Object.keys(root).find((k) => k.startsWith("__reactContainer$"));
    if (!k) return [];
    const found = [], stack = [root[k]];
    for (let n = 0; stack.length > 0 && n < 200000; n += 1) {{
      const f = stack.pop();
      if (!f) continue;
      const p = f.memoizedProps;
      if (p && typeof p.forkConversationId === "string" && typeof p.onRetry === "function" && p.isResuming === false) found.push(p);
      if (f.sibling) stack.push(f.sibling);
      if (f.child) stack.push(f.child);
    }}
    return found;
  }};
  const tick = () => {{
    if (Date.now() > s.until) {{
      delete w.__superbaResumeRetry;
      return;
    }}
    try {{
      if (s.left > 0 && Date.now() - s.last >= {gap}) {{
        const found = notices();
        if (found.length > 0) {{
          s.left -= 1;
          s.last = Date.now();
          found.forEach((p) => {{
            try {{ Promise.resolve(p.onRetry()).catch(() => {{}}); }} catch (e) {{}}
          }});
        }}
      }}
    }} catch (e) {{}}
    setTimeout(tick, 1000);
  }};
  setTimeout(tick, 1000);
  return "started";
}})()"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_calls_only_the_notices_retry_handler() {
        let js = watch_js(AFTER_RESTART);
        assert!(js.contains("Date.now() + 60000"), "{js}");
        assert!(js.contains(r#"typeof p.forkConversationId === "string""#));
        assert!(js.contains(r#"typeof p.onRetry === "function""#));
        assert!(js.contains("p.isResuming === false"));
        assert!(js.contains(&format!("left: {MAX_RETRIES}")));
        assert!(js.contains("Date.now() - s.last >= 3000"));
        // Returns at once; the watch runs in the page.
        assert!(js.contains(r#"return "started";"#));
        assert!(js.contains(r#"return "extended";"#));
        assert!(!js.contains("await "));
    }

    #[test]
    fn braces_are_balanced() {
        let js = watch_js(AFTER_RESTART);
        assert_eq!(js.matches('{').count(), js.matches('}').count(), "{js}");
        assert_eq!(js.matches('(').count(), js.matches(')').count(), "{js}");
    }
}
