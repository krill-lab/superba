"""PAT mode on Windows (MATRIX.md W38): a Krill profile's key as a personal access
token on ChatGPT 26.1123, API key -> PAT -> API key, against the mock relay.

From the state the core path leaves (the profile on a test line in API-key mode,
the router off, ChatGPT opened by Superba with a thread):
- `spb switch --auth pat` is a full restart ("Switching between an API key and a
  personal access token"): auth.json holds the token, config.toml points
  chatgpt_base_url / openai_base_url at the line, HKCU\\Environment has
  CODEX_AUTHAPI_BASE_URL = the line, and the relaunched app signs in to the token's
  account on the line (whoami, wham/accounts/check) with no login page and no
  "Account is not confirmed" / workspace error. Every listed thread stays listed,
  the window returns to the open thread, and a turn in it reaches the line with the
  account header and the thread's history.
- A message sent while a turn runs (the mock holds an E2E-LONG answer) is sent after
  it, with no account error (user bug 139 on 26.1106).
- The app's built-in image tool: the mock answers an E2E-IMG prompt with a call of
  Codex's `exec` tool running `tools.image_gen__imagegen`, and
  `.../images/generations` with a 64x64 PNG; the request must reach the line and
  the picture must be shown.
- `spb switch --auth apikey` is a full restart back: auth.json API-key shaped, the
  variable cleared, every thread (with the one made in PAT mode) listed, a turn
  with the bearer key only.

The mock lines block whoami / wham like an edge (so Automatic resolves to the API
key elsewhere); this scenario lifts the block for its run (Net.mock_control).
Values of auth.json and the key are compared, never printed.
"""

import json
import re
import time

import flows
from app import App, AppError
from runner import scenario

# Texts that must never show in the window in either mode (as e2e/lib/scenarios_v5.py).
ACCOUNT_ERRORS = re.compile(
    r"Account is not confirmed|not confirmed|Choose a workspace|Select a workspace|workspace (is )?(unavailable|required)"
    r"|Sign in to ChatGPT|Log in to ChatGPT|Your session has expired",
    re.I,
)
REASON = "Switching between an API key and a personal access token"
WHOAMI = "/v1/user-auth-credential/whoami"
ACCOUNTS = "/backend-api/wham/accounts/check"
# Images the generated picture can be shown as (64 x 64, windows_mockrelay.png).
IMAGES_JS = ("JSON.stringify([...document.images].filter((i) => i.getClientRects().length > 0)"
             ".map((i) => [i.naturalWidth, i.naturalHeight, String(i.src).slice(0, 16)]))")
LONG_SECS = 35


def _unquote(v):
    return v.strip().strip('"') if isinstance(v, str) else v


def account_errors(a):
    try:
        text = a.body_text()
    except Exception:
        return ["<renderer did not answer>"]
    return sorted({m.group(0) for m in ACCOUNT_ERRORS.finditer(text or "")})


def thread_keys(a, open_thread=None, every=False):
    """The sidebar's threads as comparable keys. Row ids are `<host>:<thread id>` (26.1123);
    a thread started in this window keeps a `client-new-thread:<uuid>` row id until the app
    restarts, so such a row stands for the open thread when it is the selected one, else
    for its title. every=True (the listing after a restart) gives each row's id and title."""
    keys = set()
    for r in a.probe()["rows"]:
        raw, title = r.get("id") or "", "title:" + (r.get("title") or "")
        tid = raw.rsplit(":", 1)[-1]
        placeholder = "client-new-thread" in raw
        if every:
            keys |= {title} if placeholder else {tid, title}
        elif placeholder:
            keys.add(open_thread if (r.get("selected") and open_thread) else title)
        elif raw:
            keys.add(tid)
    return keys


def wait_listed(a, before, timeout=60):
    end = time.time() + timeout
    keys = Keys()
    while time.time() < end:
        try:
            rows = a.probe()["rows"]
            keys = Keys(thread_keys(a, every=True))
            keys.rows = len(rows)
        except AppError:
            keys = Keys()
        if before <= keys:
            return keys
        time.sleep(2)
    return keys


def listed_check(s, before, after, n_before, label):
    """Every key listed before is listed after. A thread known only by its title (a
    `client-new-thread` row) may have been renamed by the app meanwhile: missing titles
    alone pass when every thread id is there and there are at least as many rows."""
    missing = sorted(before - after)
    ids_missing = [k for k in missing if not k.startswith("title:")]
    rows_after = getattr(after, "rows", None)
    if missing and not ids_missing and rows_after is not None and rows_after >= n_before:
        s.info(f"{label}: titles not found again {missing} (renamed by the app?), but every id is listed and "
               f"{rows_after} rows >= {n_before} before")
        missing = []
    s.check(not missing, f"{label}: {n_before} threads before, {rows_after} "
                         f"rows now, missing {missing}")


class Keys(set):
    rows = None


def listed_now(a, open_thread):
    try:
        return thread_keys(a, open_thread)
    except AppError:
        return set()


def wait_conversation(a, want, timeout=45):
    end = time.time() + timeout
    cur = None
    while time.time() < end:
        try:
            cur = a.probe(retries=3)["conversation"]
        except AppError:
            cur = None
        if cur == want:
            return cur
        time.sleep(2)
    return cur


def responses(run, since, marker):
    return [e for e in run.net.responses_posts(since) if (e.get("last_user") or "").startswith(marker)]


def wait_responses(run, since, marker, timeout=180, done=None):
    """POST .../responses whose last user text starts with `marker` (newest last);
    done(entries) can ask for more than the first one."""
    end = time.time() + timeout
    while time.time() < end:
        got = responses(run, since, marker)
        if got and (done is None or done(got)):
            return got
        time.sleep(2)
    return responses(run, since, marker)


def entries(run, since, path=None, pred=None):
    out = []
    for e in run.net.entries(since):
        if path and e.get("path") != path:
            continue
        if pred and not pred(e):
            continue
        out.append(e)
    return out


def fmt(e):
    if not e:
        return "none"
    keys = ("line", "path", "status", "auth_kind", "account_ok", "n_input", "markers", "answer", "encoding")
    return "{" + ", ".join(f"{k}={e.get(k)!r}" for k in keys if k in e) + "}"


def auth_shape(run):
    """auth.json's keys and how its values relate to the test key (no value is returned)."""
    auth = run.guest_json(run.guest["CODEX_HOME"] + r"\auth.json") or {}
    key = run.net.key
    return {"keys": sorted(auth),
            "token_is_key": auth.get("personal_access_token") == key,
            "api_key_is_key": auth.get("OPENAI_API_KEY") == key,
            "auth_mode": auth.get("auth_mode") if auth.get("auth_mode") in ("apikey", "chatgpt", None) else "<other>"}


def profile_modes(run):
    prof = run.guest_json(run.guest["DATA"] + r"\profiles.json") or {}
    return {p.get("id"): p.get("auth_mode") for p in prof.get("profiles", []) if isinstance(p, dict)}


def shot(t, s, a, name):
    try:
        p = t.evdir / f"{t.seq():02d}-{name}.png"
        a.shot(p)
        s.add_evidence(p)
    except Exception as e:
        s.info(f"app screenshot {name} not taken: {e}")


def app_text(t, s, a, name):
    try:
        s.save(name, (a.body_text() or "")[-4000:])
    except Exception as e:
        s.info(f"app text not saved: {e}")


def turn(t, s, a, marker, since=None, new_chat=False, timeout=180):
    """One turn: returns the relay entry of its first Responses POST (or None)."""
    run = t.run
    if new_chat:
        a.new_chat()
        time.sleep(1.5)
    since = since or time.time()
    a.send_turn(f"{marker}: reply with exactly the text PONG")
    got = wait_responses(run, since, marker, timeout=timeout)
    if not got:
        app_text(t, s, a, f"app-text-{marker}.txt")
        shot(t, s, a, f"no-turn-{marker}")
    s.check(bool(got), f"{marker} reached the line: {fmt(got[0] if got else None)}")
    try:
        a.wait_idle(180)
    except AppError as e:
        s.check(False, f"{marker} finished in the window: {e}")
    return got[0]


def switch_auth(t, s, a, mode, line, label):
    """spb switch --auth MODE: a full restart; returns (result, t0, old main, new main)."""
    run = t.run
    m0 = a.main()
    s.check(m0 is not None, f"ChatGPT running before the switch (pid {m0 and m0['pid']})")
    t0 = time.time()
    r = run.spb("switch", "--auth", mode, "--countdown", "0", "--yes", timeout=600, label=label)
    out = r["stdout"] + "\n" + r["stderr"]
    s.check(r["code"] == 0, f"spb switch --auth {mode}: exit {r['code']} in {r['ms'] / 1000:.0f} s [{r['transcript']}]")
    s.check("Full restart" in out, "planned as a full restart of ChatGPT")
    s.check(REASON in out, f"reason shown: {REASON!r}")
    m1 = a.wait_main(180, not_pid=m0["pid"])
    s.check(m1 is not None and m1["pid"] != m0["pid"],
            f"ChatGPT relaunched with a debugging port: main {m0['pid']} -> {m1 and m1['pid']}")
    return r, t0, m0, m1


def window_ready(t, s, a, label):
    """The relaunched window: onboarding / modals answered, composer usable."""
    try:
        steps, p = a.onboarding(240)
    except AppError as e:
        s.save(f"app-diagnose-{label}.json", a.diagnose())
        app_text(t, s, a, f"app-text-{label}.txt")
        shot(t, s, a, f"not-ready-{label}")
        s.check(False, f"the relaunched window became usable: {e}")
    if steps:
        s.info(f"answered in the relaunched window: {steps}")
    s.check(a.composer_ready(300), f"composer usable after the restart: {a.composer_error or 'ok'}")
    # 26.1123 replaces its first window once the token's account is confirmed: let it settle.
    time.sleep(8)
    s.check(a.composer_ready(120), f"composer still usable after the window settled: {a.composer_error or 'ok'}")
    return a.probe()


@scenario("W38", "PAT mode: API key -> personal access token -> API key (full restarts, threads, queued "
          "message, image tool)", area="switch", net="mock", needs=("turn",), conflicts=("router_on",),
          bugs=(139,))
def w38(t):
    run = t.run
    a = App(run)
    line = run.state.get("line", "a")
    url = run.net.line_url(line)
    ctx = {}
    try:
        _w38(t, a, line, url, ctx)
    finally:
        try:
            run.net.mock_control(edge_open=[])
        except Exception as e:
            run.log(f"  mock edge block not restored: {e}")


def _w38(t, a, line, url, ctx):
    run = t.run
    with t.step("API-key state before: a turn in the open thread with the bearer key only") as s:
        run.net.mock_control(edge_open=sorted(run.net.ports), long_secs=LONG_SECS)
        s.info(f"mock line {line} ({url}) answers whoami / wham as a PAT line for this scenario")
        shape = auth_shape(run)
        s.info(f"auth.json keys {shape['keys']}, profiles' auth modes {profile_modes(run)}")
        s.check("personal_access_token" not in shape["keys"] and shape["api_key_is_key"],
                "auth.json holds the test key as an API key")
        s.check("CODEX_AUTHAPI_BASE_URL" not in (run.user_env() or {}), "no CODEX_AUTHAPI_BASE_URL in HKCU\\Environment")
        if not a.probe()["conversation"]:
            turn(t, s, a, "E2E-K00", new_chat=True)
        e = turn(t, s, a, "E2E-K0")
        s.check(e.get("line") == line and e.get("auth_kind") == "bearer",
                f"answered on line {line} with the bearer key only: {fmt(e)}")
        p = a.probe()
        ctx["thread0"] = p["conversation"]
        ctx["history"] = list(e.get("markers") or [])
        ctx["before"] = listed_now(a, ctx["thread0"])
        s.check(bool(ctx["thread0"]), f"open thread {ctx['thread0']}; {len(ctx['before'])} threads listed; "
                                      f"history markers {ctx['history']}")
        shot(t, s, a, "before-pat")

    with t.step("spb switch --auth pat: full restart, token, auth address") as s:
        r, t0, m0, m1 = switch_auth(t, s, a, "pat", line, "auth-pat")
        ctx["t_pat"] = t0
        shape = auth_shape(run)
        s.check(shape["keys"] == ["OPENAI_API_KEY", "personal_access_token"] and shape["token_is_key"]
                and shape["api_key_is_key"],
                f"auth.json PAT-shaped: keys {shape['keys']}, token = the key {shape['token_is_key']}, "
                f"OPENAI_API_KEY = the key {shape['api_key_is_key']} (values not shown)")
        cfg = run.guest_read(run.guest["CODEX_HOME"] + r"\config.toml") or ""
        s.save("config-pat.toml", cfg.replace(run.net.key, "<key>"))
        own = {k: _unquote(v) for k, v in flows.owned_keys(cfg).items()}
        s.check(own.get("chatgpt_base_url") == url + "/backend-api/",
                f"config.toml chatgpt_base_url = {own.get('chatgpt_base_url')}")
        s.check(own.get("openai_base_url") == url + "/backend-api/codex",
                f"config.toml openai_base_url = {own.get('openai_base_url')}")
        s.check(own.get("model_provider") in (None, "openai"), f"model_provider = {own.get('model_provider')}")
        env = (run.user_env() or {}).get("CODEX_AUTHAPI_BASE_URL")
        s.check(env == url, f"HKCU\\Environment CODEX_AUTHAPI_BASE_URL = {env} (line {line}: {url})")
        modes = profile_modes(run)
        s.check("personal_access_token" in modes.values(), f"the profile keeps the choice: {modes}", soft=True)

    with t.step("PAT window: signed in to the account on the line, no login page or account error") as s:
        p = window_ready(t, s, a, "pat")
        s.check(not p["login"], "no login page")
        errs = account_errors(a)
        if errs:
            app_text(t, s, a, "app-text-pat.txt")
        s.check(not errs, f"no account or workspace error in the window: {errs}")
        who = entries(run, ctx["t_pat"], WHOAMI, lambda e: e.get("line") == line)
        acc = entries(run, ctx["t_pat"], ACCOUNTS, lambda e: e.get("line") == line)
        s.save("pat-signin-requests.json", who + acc)
        s.check(any(e.get("status") == 200 for e in who),
                f"the app asked the line's whoami (its auth address came through): {[fmt(e) for e in who[:4]]}")
        s.check(any(e.get("status") == 200 for e in acc),
                f"the app confirmed the account (wham/accounts/check): {[fmt(e) for e in acc[:4]]}")
        # (Superba's unauthenticated latency probes expect the line's JSON 401: auth_kind none.)
        bad = [e for e in entries(run, ctx["t_pat"]) if e.get("status") in (401, 403) and e.get("auth_kind") != "none"]
        s.check(not bad, f"no signed-in request refused by the line: {[fmt(e) for e in bad[:4]]}")
        missing = sorted({e.get("path") for e in entries(run, ctx["t_pat"]) if e.get("status") == 404})
        if missing:
            s.info(f"paths the mock does not serve (404) asked in PAT mode: {missing[:12]}")
        after = wait_listed(a, ctx["before"])
        listed_check(s, ctx["before"], after, len(ctx["before"]), "every earlier thread still listed")
        cur = wait_conversation(a, ctx["thread0"])
        s.check(cur == ctx["thread0"], f"the window returned to the open thread: {ctx['thread0']} -> {cur}")
        shot(t, s, a, "after-pat-restart")
        s.shot("pat-window-full", full=True)

    with t.step("PAT turn in the open thread: account header, history") as s:
        e = turn(t, s, a, "E2E-P1")
        s.check(e.get("line") == line and e.get("auth_kind") == "account" and e.get("account_ok") is True,
                f"answered on line {line} with the account sign-in (chatgpt-account-id): {fmt(e)}")
        hist = [m for m in ctx["history"] if m not in (e.get("markers") or [])]
        s.check(not hist and len(e.get("markers") or []) > len(ctx["history"]),
                f"it carries the thread's history: markers {e.get('markers')} (before {ctx['history']})")
        cur = a.probe()["conversation"]
        s.check(cur == ctx["thread0"], f"the turn stayed in the thread: {cur}")
        errs = account_errors(a)
        s.check(not errs, f"no account error after the turn: {errs}")
        ctx["pat_markers"] = list(e.get("markers") or [])

    with t.step("PAT: a message sent while a turn runs is sent, with no account error", required=False) as s:
        since = time.time()
        a.send_turn("E2E-LONG-P: reply with exactly the text PONG")
        long = wait_responses(run, since, "E2E-LONG-P", timeout=120)
        s.check(bool(long), f"the long turn reached the line (held {LONG_SECS} s by the mock): "
                            f"{fmt(long[0] if long else None)}")
        time.sleep(2)
        running = a.probe()["stop"]
        s.check(running, "the turn is running (Stop shown)")
        sent_at = time.time()
        a.send_turn("E2E-PQ: reply with exactly the text PONG", wait_ready=60)
        time.sleep(3)
        shot(t, s, a, "queued-while-running")
        errs = account_errors(a)
        s.check(not errs, f"the message was taken while the turn ran: errors {errs}")
        q = wait_responses(run, sent_at, "E2E-PQ", timeout=LONG_SECS + 150)
        if not q:
            app_text(t, s, a, "app-text-queued.txt")
        s.check(bool(q), f"the queued message was sent: {fmt(q[0] if q else None)}")
        if q and long:
            s.check(q[0].get("auth_kind") == "account" and q[0].get("status") == 200,
                    f"with the account sign-in, answered: {fmt(q[0])}")
            gap = q[0]["ts"] - long[0]["ts"]
            s.info(f"sent {gap:.1f} s after the long turn's request (the mock holds that answer {LONG_SECS} s): "
                   + ("the app sent it into the running turn (steer) rather than after it" if gap < LONG_SECS
                      else "the app queued it until the turn ended"))
        try:
            a.wait_idle(180)
        except AppError as ex:
            s.check(False, f"both turns finished: {ex}")
        time.sleep(2)
        errs = account_errors(a)
        if errs:
            app_text(t, s, a, "app-text-after-queue.txt")
        s.check(not errs, f"no account error after the queued message: {errs}")
        shot(t, s, a, "after-queued")

    with t.step("PAT: the built-in image tool in a new thread reaches the line, the picture is shown",
                required=False) as s:
        since = time.time()
        a.new_chat()
        time.sleep(1.5)
        a.send_turn("E2E-IMG: Use your built-in image generation tool to create a small picture of a plain red "
                    "square. Do not write code and do not use the shell.")
        first = wait_responses(run, since, "E2E-IMG", timeout=180)
        s.check(bool(first), f"the image turn reached the line: {fmt(first[0] if first else None)}")
        offered = bool(first and first[0].get("image_tool"))
        if first:
            s.save("image-turn-request.json", {k: first[0].get(k) for k in ("model", "image_tool", "tools", "n_input")})
        s.check(offered, f"the app offers its image tool (image_gen.imagegen) in PAT mode: "
                         f"{first[0].get('image_tool') if first else None}", soft=True)
        if not offered:
            s.info(f"NOTE: the request offered no image tool (model {first[0].get('model') if first else None}; "
                   f"tools {(first[0].get('tools') if first else None)}), so the mock answered text and the image "
                   f"request check is skipped (not a pass)")
        else:
            gen = []
            end = time.time() + 180
            while time.time() < end and not gen:
                gen = [e for e in entries(run, since) if e.get("mock") == "image"]
                time.sleep(2)
            s.save("image-requests.json", gen)
            s.check(bool(gen), f"Codex called images/generations on the line: {[fmt(e) for e in gen]}")
            if gen:
                s.check(gen[0].get("line") == line and gen[0].get("path", "").endswith("/backend-api/codex/images/generations")
                        and gen[0].get("auth_kind") == "account",
                        f"at <openai_base_url>/images/generations with the account sign-in: {fmt(gen[0])} "
                        f"model {gen[0].get('model')}, size {gen[0].get('size')}")
            out = []
            end = time.time() + 180
            while time.time() < end and not out:
                out = [e for e in run.net.responses_posts(since) if e.get("last_kind") == "tool_output"]
                time.sleep(2)
            s.check(bool(out), f"the tool's result went back to the model: {fmt(out[0] if out else None)}")
            try:
                a.wait_idle(180)
            except AppError as ex:
                s.check(False, f"the image turn finished: {ex}")
            time.sleep(3)
            imgs = json.loads(a.eval(IMAGES_JS) or "[]")
            s.info(f"images in the window: {imgs[:8]}")
            shot(t, s, a, "image-turn")
            if not any(w == 64 and h == 64 for w, h, _ in imgs):
                app_text(t, s, a, "app-text-image.txt")
            s.check(any(w == 64 and h == 64 for w, h, _ in imgs), "the generated 64x64 picture is shown in the thread")
        errs = account_errors(a)
        s.check(not errs, f"no account error under the image turn: {errs}")
        ctx["pat_thread"] = a.probe()["conversation"]

    with t.step("spb switch --auth apikey: full restart back, API-key auth, variable cleared") as s:
        open_thread = a.probe()["conversation"]
        before = listed_now(a, open_thread)
        ctx["before_api"] = before
        ctx["open_api"] = open_thread
        s.info(f"before: open thread {open_thread}, {len(before)} threads listed")
        r, t0, m0, m1 = switch_auth(t, s, a, "apikey", line, "auth-apikey")
        ctx["t_api"] = t0
        shape = auth_shape(run)
        s.check("personal_access_token" not in shape["keys"] and shape["api_key_is_key"]
                and shape["auth_mode"] == "apikey",
                f"auth.json API-key shaped: keys {shape['keys']}, auth_mode {shape['auth_mode']} (values not shown)")
        cfg = run.guest_read(run.guest["CODEX_HOME"] + r"\config.toml") or ""
        s.save("config-apikey.toml", cfg.replace(run.net.key, "<key>"))
        own = {k: _unquote(v) for k, v in flows.owned_keys(cfg).items()}
        s.check(own.get("chatgpt_base_url") != url + "/backend-api/",
                f"chatgpt_base_url no longer on the line: {own.get('chatgpt_base_url')}")
        s.check((own.get("openai_base_url") or "").startswith(url),
                f"openai_base_url still on line {line}: {own.get('openai_base_url')}")
        env = run.user_env() or {}
        s.check("CODEX_AUTHAPI_BASE_URL" not in env,
                f"CODEX_AUTHAPI_BASE_URL cleared from HKCU\\Environment: {env.get('CODEX_AUTHAPI_BASE_URL')}")
        modes = profile_modes(run)
        s.check("personal_access_token" not in modes.values(), f"the profile is back on the API key: {modes}",
                soft=True)

    with t.step("API-key window: every thread listed, the open one kept, a turn with the bearer key") as s:
        p = window_ready(t, s, a, "apikey")
        s.check(not p["login"], "no login page")
        errs = account_errors(a)
        s.check(not errs, f"no account or workspace error: {errs}")
        after = wait_listed(a, ctx["before_api"])
        listed_check(s, ctx["before_api"], after, len(ctx["before_api"]),
                     "every thread still listed (with the one made in PAT mode)")
        for name in ("thread0", "pat_thread"):
            if ctx.get(name):
                s.check(ctx[name] in after, f"{name} {ctx[name]} listed")
        cur = wait_conversation(a, ctx["open_api"])
        s.check(cur == ctx["open_api"], f"the window returned to the open thread: {ctx['open_api']} -> {cur}")
        shot(t, s, a, "after-apikey-restart")
        e = turn(t, s, a, "E2E-A1")
        s.check(e.get("line") == line and e.get("auth_kind") == "bearer",
                f"answered on line {line} with the bearer key only: {fmt(e)}")
        acct = [x for x in entries(run, ctx["t_api"]) if x.get("auth_kind") == "account"]
        s.check(not acct, f"no request with a chatgpt-account-id header since the switch: {[fmt(x) for x in acct[:4]]}")
        if ctx.get("pat_thread") and ctx["pat_thread"] == ctx["open_api"]:
            s.check("E2E-IMG" in (e.get("markers") or []),
                    f"the thread made in PAT mode goes on with its history: markers {e.get('markers')}")
        run.state["thread"] = a.probe()["conversation"]
