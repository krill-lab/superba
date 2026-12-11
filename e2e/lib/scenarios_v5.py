"""Scenarios s25-s26 of the Superba e2e run: PAT mode (personal access token)
as an option of a Krill profile, next to the default API key. Registered into
scenarios.SCENARIOS; the order is scenarios.ORDER (after s6: the app is up on
profile e2e, line B, in API-key mode).

s25 switches the profile to its key as a personal access token and checks the
following:
- ChatGPT restarts and signs in to the token's account (whoami,
  wham/accounts/check) with the line's auth address in its environment.
- No "Account is not confirmed" or account/workspace error appears, including
  for a message queued while a turn runs (user bug 139 on 26.1106).
- Every earlier conversation is still listed, and the open one goes on with its
  history.
- The app's built-in image generation works (the forwarders answer
  `.../images/generations` with a generated picture).

s26 switches back to the API key and checks that everything is listed and
resumable again, with no account sign-in.

Same rules as scenarios.py: real binaries, the real desktop app and Codex, an
isolated HOME, every process inside the run's namespace, no key or token
printed.
"""

import json
import re
import time

import infra
from scenarios import (
    Check, _with_cdp, account_header_requests, acall, api_key_auth, app_procs, check_pat_mode, config,
    fmt_entry, finish, flatten, pat_auth, probe, rc_auth_origins, scenario, send_turn, server_env, shot,
    spb_stream, start_long_turn, wait_turn,
)

# Texts that must never show in the window in either mode.
ACCOUNT_ERRORS = re.compile(
    r"Account is not confirmed|not confirmed|Choose a workspace|Select a workspace|workspace (is )?(unavailable|required)"
    r"|Sign in to ChatGPT|Log in to ChatGPT|Your session has expired",
    re.I,
)
# Images the generated picture can be shown as (64 x 64, see linefwd.png).
IMAGES_JS = ("JSON.stringify([...document.images].filter((i) => i.getClientRects().length > 0)"
             ".map((i) => [i.naturalWidth, i.naturalHeight, String(i.src).slice(0, 16)]))")


def body_text(run):
    return acall(_with_cdp(run, lambda c: c.body_text())) or ""


def account_errors(run):
    return sorted({m.group(0) for m in ACCOUNT_ERRORS.finditer(body_text(run))})


def thread_ids(run):
    """Thread ids of the sidebar rows (row ids are `<host>:<thread id>`)."""
    return {r["id"].split(":", 1)[-1] for r in probe(run)["rows"] if r.get("id")}


def wait_window(run, c, main_before, label):
    """The relaunched app's window: composer up, no login page."""
    main, servers = infra.wait_for(
        f"relaunched app ({label})",
        lambda: (lambda r: r if r[0] and r[0] != main_before and r[1] else None)(app_procs(run)), 120)
    p = infra.wait_for(f"renderer ready ({label})", lambda: (lambda x: x if x["composer"] else None)(probe(run)), 90)
    # The sidebar fills in after the composer; the window may be replaced once
    # the token's account is confirmed (26.1123), so wait for it to settle.
    time.sleep(6)
    return main, servers, probe(run)


def listed_again(run, before, timeout=45):
    try:
        return infra.wait_for("earlier threads listed", lambda: (lambda ids: ids if before <= ids else None)(thread_ids(run)),
                              timeout, 1)
    except TimeoutError:
        return thread_ids(run)


def profile_auth(run):
    prof = next((x for x in json.loads((run.data_dir / "profiles.json").read_text()).get("profiles", [])
                 if x.get("id") == "e2e"), {})
    return prof.get("auth_mode")


@scenario("s25")
def s25(run):
    c = Check()
    main0, _ = app_procs(run)
    p0 = probe(run)
    thread0 = p0["conversation"]
    before = thread_ids(run)
    c.info(f"before: open thread {thread0}, {len(before)} threads listed, profile auth {profile_auth(run)}")
    res = spb_stream(run, "switch", "--auth", "pat", "--countdown", "0", "--yes", label="s25-switch-pat")
    c.ok(res["rc"] == 0 and "Full restart" in res["all"]
         and "Switching between an API key and a personal access token" in res["all"],
         f"switch to a personal access token: a full restart for the change of sign-in, exit 0 in {res['secs']} s [{res['log']}]")
    main1, servers1, p = wait_window(run, c, main0, "PAT")
    c.ok(main1 != main0 and not infra.pid_alive(main0), f"app relaunched: main {main0} -> {main1}")
    line = "b"
    c.ok(server_env(main1) == run.line_url(line),
         f"the app was started with CODEX_AUTHAPI_BASE_URL = line {line.upper()}: {server_env(main1)}")
    check_pat_mode(c, run, line, res["t0"], app_pids=[main1, *servers1])
    cfg = flatten(config(run))
    c.ok(cfg.get("chatgpt_base_url") == run.line_url(line) + "/backend-api/"
         and cfg.get("openai_base_url") == run.line_url(line) + "/backend-api/codex",
         f"config: chatgpt_base_url {cfg.get('chatgpt_base_url')}, openai_base_url {cfg.get('openai_base_url')}")
    origins = rc_auth_origins(run)
    c.ok(origins and all(v == run.line_url(line) for v in origins.values()),
         f"terminal Codex gets the auth address too (shell start files): {origins}")
    c.ok(profile_auth(run) == "personal_access_token", f"the profile keeps the choice: auth_mode {profile_auth(run)}")
    c.ok(not p["login"], "no login page")
    errs = account_errors(run)
    c.ok(not errs, f"no account or workspace error in the window: {errs}")
    after = listed_again(run, before)
    c.ok(before <= after, f"every earlier thread still listed: {len(before)} before, {len(after)} now, missing {sorted(before - after)}")
    p = probe(run)
    c.ok(p["conversation"] == thread0, f"the window returned to the open thread: before {thread0}, after {p['conversation']}")
    c.info("screenshot: " + shot(run, "s25-after-relaunch"))

    # The open thread goes on with its history, signed in to the account.
    since = time.time()
    send_turn(run, "E2E-P1: reply with exactly the text PONG-P1")
    ln, e = wait_turn(run, "E2E-P1", since)
    c.ok(ln == line and e["auth_kind"] == "account", f"turn in the earlier thread on line {line.upper()} with the account sign-in -> {fmt_entry(e)}")
    c.ok(e["n_input"] > (run.d.get("t2_inputs") or 1), f"it carries the thread's history: {e['n_input']} input items")
    c.ok(probe(run)["conversation"] == thread0, "the turn stayed in the earlier thread")

    # A message typed while a turn runs is queued and sent after it (26.1106
    # failed it with "Account is not confirmed", user bug 139).
    used = []
    marker = start_long_turn(run, c, "E2E-LONG-P", used)
    since = time.time()
    send_turn(run, "E2E-PQ: reply with exactly the text PONG-PQ")
    time.sleep(2)
    errs = account_errors(run)
    c.ok(not errs, f"the queued message was accepted while {marker} ran: errors {errs}")
    try:
        ln, e = wait_turn(run, "E2E-PQ", since, timeout=240)
        c.ok(ln == line, f"the queued message was sent after the running turn: {fmt_entry(e)}")
    except TimeoutError as ex:
        c.ok(False, f"the queued message was never sent: {ex}; window errors {account_errors(run)}")

    # The app's built-in image generation (PAT only): the model calls it, Codex
    # posts to <openai_base_url>/images/generations, the picture is shown.
    since = time.time()
    send_turn(run, "E2E-IMG: Use your built-in image generation tool to create a small picture of a plain red square. "
                   "Do not write code and do not use the shell.")
    try:
        ln, e = wait_turn(run, "E2E-IMG", since, timeout=240)
    except TimeoutError as ex:
        ln, e = None, None
        c.ok(False, f"image turn did not reach a line: {ex}")
    gen = infra.wait_for("image generation request", lambda: [
        x for x in infra.fwd_entries(run, line, since) if x.get("mock") == "image"] or None, 180, 2) if e else []
    c.ok(bool(gen), f"Codex called the built-in image generation on line {line.upper()}: "
                    f"{[(x.get('path'), x.get('model'), x.get('size'), x.get('auth_kind')) for x in gen]}")
    try:
        infra.wait_for("image turn finished", lambda: None if probe(run)["stop"] else True, 180, 2)
    except TimeoutError:
        pass
    time.sleep(3)
    imgs = json.loads(acall(_with_cdp(run, lambda c2: c2.eval(IMAGES_JS))) or "[]")
    c.ok(any(w == 64 and h == 64 for w, h, _ in imgs), f"the generated picture is shown in the thread: images {imgs}")
    text = body_text(run)
    c.ok("missing field" not in text and not account_errors(run), "no error under the image turn")
    run.d["image_thread"] = probe(run)["conversation"]
    run.save()
    c.info("screenshot: " + shot(run, "s25-image"))
    finish(run, "s25", c)


@scenario("s26")
def s26(run):
    c = Check()
    main0, _ = app_procs(run)
    thread0 = probe(run)["conversation"]
    before = thread_ids(run)
    image_thread = run.d.get("image_thread")
    res = spb_stream(run, "switch", "--auth", "apikey", "--countdown", "0", "--yes", label="s26-switch-apikey")
    c.ok(res["rc"] == 0 and "Full restart" in res["all"]
         and "Switching between an API key and a personal access token" in res["all"],
         f"back to the API key: a full restart, exit 0 in {res['secs']} s [{res['log']}]")
    main1, servers1, p = wait_window(run, c, main0, "API key")
    c.ok(main1 != main0, f"app relaunched: main {main0} -> {main1}")
    c.ok(server_env(main1) is None and all(server_env(s) is None for s in servers1),
         f"no CODEX_AUTHAPI_BASE_URL in the app's processes: {[server_env(x) for x in (main1, *servers1)]}")
    c.ok(api_key_auth(run) and not pat_auth(run), "auth.json is API-key shaped again")
    cfg = flatten(config(run))
    c.ok("chatgpt_base_url" not in cfg, f"chatgpt_base_url removed: {cfg.get('chatgpt_base_url')}")
    c.ok(not rc_auth_origins(run), f"the shell start files no longer export an auth address: {rc_auth_origins(run)}")
    c.ok(profile_auth(run) == "apikey", f"the profile is back on the API key: auth_mode {profile_auth(run)}")
    c.ok(not p["login"] and not account_errors(run), f"no login page, no account error: {account_errors(run)}")
    after = listed_again(run, before)
    c.ok(before <= after, f"every thread still listed (with the one made in PAT mode): missing {sorted(before - after)}")
    c.ok(not image_thread or image_thread in after, f"the image thread {image_thread} is listed")
    p = probe(run)
    c.ok(p["conversation"] == thread0, f"the window returned to the open thread: before {thread0}, after {p['conversation']}")
    since = time.time()
    send_turn(run, "E2E-P3: reply with exactly the text PONG-P3")
    ln, e = wait_turn(run, "E2E-P3", since)
    c.ok(ln == "b" and e["auth_kind"] == "bearer", f"turn in the same thread with the API key -> {fmt_entry(e)}")
    c.ok(not account_header_requests(run, since), "no request with a chatgpt-account-id header since")
    c.info("screenshot: " + shot(run, "s26-after-relaunch"))
    finish(run, "s26", c)


# ---------------------------------------------------------------------------
# s27 the hot switch on the app at hand
# ---------------------------------------------------------------------------

# The first app build whose window restarts its core through the app services
# (`appServerLifecycle.restart`); earlier builds take the restart message.
LIFECYCLE_FROM = (26, 1209)
# Superba's own log lines (superba_appctl at info) in the switch transcript.
ROUTE_RE = re.compile(r'restart requested.*?route="?(\w+)')
REFRESH_RE = re.compile(r'configuration queries read again.*?refresh="?((?:not )?fresh after \d+ ms|no query cache)')
APPCTL_LOG = {"RUST_LOG": "warn,superba_appctl=info"}


def app_version(run):
    from pathlib import Path

    meta = Path(run.d["app_dir"]) / "resources" / "linux-package-metadata.json"
    try:
        return json.loads(meta.read_text()).get("version") or ""
    except (OSError, ValueError):
        return ""


def hot_step(run, c, label, *args, want):
    """`spb <args>` on the applied profile: a hot switch through the route the
    app takes, without the 30 s wait or the full restart, with the window's
    configuration read again from the new core."""
    from scenarios import elapsed_of
    from scenarios_v2 import hot_switch_ok
    from scenarios_v3 import app_servers

    before = app_servers(run)
    res = spb_stream(run, *args, "--countdown", "0", "--yes", label=label, extra_env=APPCTL_LOG)
    hot_switch_ok(c, res, before, app_servers(run), "spb " + " ".join(args))
    route = (ROUTE_RE.search(res["all"]) or [None, None])[1]
    c.ok(route == want, f"spb {' '.join(args)}: the app restarted its core through the {route} route (expected {want})")
    secs = elapsed_of(res)
    c.ok("could not be restarted in place" not in res["all"] and "Closing ChatGPT" not in res["all"]
         and secs is not None and secs < 20,
         f"spb {' '.join(args)}: no wait for a core that never comes and no full restart (switch done in {secs} s)")
    refresh = (REFRESH_RE.search(res["all"]) or [None, None])[1]
    c.ok(bool(refresh) and refresh.startswith("fresh"), f"spb {' '.join(args)}: the window read the configuration from the new core: {refresh}")
    return res


# The speed switch of the composer's model menu: up to 26.1123 the label names
# the tier ("6 Astra Ultrafast"); 26.1209 shows a bolt and puts a "Fast mode"
# check item (aria-checked) at the top of the menu.
FAST_TOGGLE_JS = ("(() => { for (const w of document.querySelectorAll('[data-radix-popper-content-wrapper]')) {"
                  " const t = w.querySelector('[class*=\"FastModeToggle\"]');"
                  " if (t) return {checked: t.getAttribute('aria-checked'), label: t.getAttribute('aria-label')}; }"
                  " return null; })()")


def speed_menu(run, name):
    """The composer's model label, and the Fast check item of the menu it
    opens (None when there is none); with a screenshot of the open menu."""
    import asyncio

    from scenarios_v3 import EFFORTS

    label_js = ("[...document.querySelectorAll('button')].filter((b) => b.getClientRects().length > 0)"
                ".map((b) => (b.innerText || '').split('\\n').map((s) => s.trim()).filter(Boolean))"
                ".filter((l) => l.length >= 2 && %s.includes(l[l.length - 1])).map((l) => l[0])" % json.dumps(list(EFFORTS)))

    async def go(c):
        labels = await c.eval(label_js) or []
        label = labels[0] if labels else None
        toggle = None
        if label and await c.click_on_text(label):
            await asyncio.sleep(1.0)
            toggle = await c.eval(FAST_TOGGLE_JS)
        return label, toggle

    label, toggle = acall(_with_cdp(run, go))
    png = shot(run, name)
    for _ in range(3):
        acall(_with_cdp(run, lambda c: c.key("Escape")))
    return label, toggle, png


@scenario("s27")
def s27(run):
    from scenarios_v3 import app_turn, fmt

    c = Check()
    version = app_version(run)
    parts = tuple(int(x) for x in version.split(".")[:2] if x.isdigit())
    want = "lifecycle" if parts >= LIFECYCLE_FROM else "message"
    c.info(f"app {version}: the hot switch is expected through the {want} route")
    model0 = flatten(config(run)).get("model")
    hot_step(run, c, "s27-speed-fast", "speed", "fast", want=want)
    hot_step(run, c, "s27-model-sol", "models", "default", "gpt-6-sol", want=want)
    cfg = flatten(config(run))
    c.ok(cfg.get("service_tier") == "fast" and cfg.get("model") == "gpt-6-sol",
         f"config: model {cfg.get('model')!r}, service_tier {cfg.get('service_tier')!r}")
    # Right after the switch, a new chat starts with what the new core reports.
    line, e = app_turn(run, "E2E-HS1")
    c.ok(e.get("originator") == "Codex Desktop" and e.get("model") == "gpt-6-sol" and e.get("service_tier") == "priority",
         f"a new chat right after the hot switches: model gpt-6-sol, Fast (service_tier priority) on line {line}: {fmt(e)}")
    label, toggle, png = speed_menu(run, "s27-composer")
    c.ok("Sol" in (label or "") and ("Fast" in (label or "") or (toggle or {}).get("checked") == "true"),
         f"the composer shows the switched model and speed (Superba's speed menu): {label!r}, "
         f"Fast toggle {json.dumps(toggle)} [{png}]")
    hot_step(run, c, "s27-speed-standard", "speed", "standard", want=want)
    if model0:
        hot_step(run, c, "s27-model-back", "models", "default", model0, want=want)
    line, e = app_turn(run, "E2E-HS2")
    c.ok(e.get("model") == model0 and not e.get("tier_sent"),
         f"back to {model0}, Standard (no tier sent) in a new chat: {fmt(e)}")
    c.info("screenshot: " + shot(run, "s27-end"))
    finish(run, "s27", c)
