"""Scenario s28 of the Superba e2e run: the ChatGPT app's language and browser
features with an API key while its feature-flag service cannot be reached.
Registered into scenarios.SCENARIOS; the order is scenarios.ORDER (after s26:
the app is up on profile e2e in API-key mode).

The app reads its translations (`enable_i18n`) and the flags of browser use in
the in-app browser, browser use's Tinysky option, Chrome control, Computer Use
and the reasoning-level settings from Statsig (`ab.chatgpt.com`). Reachable,
the service turns them on for an API-key user; unreachable (as from mainland
China), the window stays English, Settings says Browser and Chrome are
"Disabled by your organization or unavailable in your region", the reasoning
levels are missing and the bundled plugins are never installed. Superba's page
script (superba-appctl speedmenu, `hook.js`) turns the translations on with
the language chosen in Superba and reads those flags as on while the service
sent nothing.

s28 relaunches the app with that host sent to a dead proxy (a PAC file in
`SUPERBA_APP_ARGS`) and Superba in Chinese, after removing the flag values the
app cached in earlier scenarios (a user who never reached the service has
none):
- control, both settings off (`spb app language app`, `spb app features off`):
  the flags read off (`NoValues`), the window is English, Settings shows
  Browser and Chrome as disabled and no reasoning levels;
- both on (language auto): an unlisted flag still reads `NoValues`, the listed
  ones read on through Superba's override; the window and its menu bar are in
  Simplified Chinese (page text, menu buttons, OCR); Settings offers Browser
  and Chrome and lists the reasoning levels; the window tells the main process
  its features (the bundled plugins are reconciled);
then relaunches the app as before (English, flag service reachable).

The bundled plugins cannot be added in this harness: the home is behind a
symlink (/tmp/sbe2e-<n>) and Codex compares the canonical marketplace path
with the uncanonical home ("marketplace `openai-bundled` is reserved"), with or
without Superba. Browser use by the model (the Browser plugin) is therefore
not exercised here.

Same rules as scenarios.py: real binaries, the real desktop app and Codex, an
isolated HOME, every process inside the run's namespace, no key or token
printed.
"""

import asyncio
import base64
import json
import re
import subprocess
import time
from pathlib import Path

import infra
from scenarios import Check, _with_cdp, acall, app_procs, finish, probe, scenario, shot, spb_stream
from scenarios_v2 import xshot

FLAG_HOST = "ab.chatgpt.com"
# The flags Superba reads as on (superba-appctl speedmenu::plan::FEATURE_GATES).
GATES = {
    "410262010": "browser use in the in-app browser",
    "1892382740": "browser use's Tinysky option",
    "410065390": "Chrome control",
    "1506311413": "Computer Use",
    "3693343337": "reasoning levels",
    "1186680773": "Ultra effort",
}
# Gates newer builds no longer check, so Superba does not fill them there (the
# reasoning levels of Settings > General show without a flag from 26.1218 on).
DROPPED = {"3693343337"}
BASE_ARGS = "--no-sandbox --disable-gpu --password-store=basic"
STATE_JS = "JSON.stringify(globalThis.__superbaSpeedMenu?.state ?? null)"
FLAGS_JS = (
    "JSON.stringify((() => { const c = globalThis.__STATSIG__?.firstInstance; if (!c) return null;"
    " const read = (id) => { const g = c.getFeatureGate(id, {disableExposureLog: true});"
    " return [g.value, g.details?.reason ?? null]; };"
    " return {status: c.loadingStatus, auth: c.getContext?.()?.user?.custom?.auth_method ?? null,"
    " gates: Object.fromEntries(%s.map((id) => [id, read(id)])), unlisted: read('superba-e2e-unlisted')}; })())"
    % json.dumps(list(GATES))
)
# The flag values the app cached (Statsig's storage provider, localStorage).
CLEAR_CACHE_JS = (
    "(async () => { const st = globalThis.__STATSIG__?.firstInstance?.dataAdapter?.storage; if (!st) return null;"
    " const keys = (await st.getAllKeys()).filter((k) => k.startsWith('statsig.cached.')"
    " || k.startsWith('statsig.last_modified_time.')); for (const k of keys) await st.removeItem(k);"
    " return JSON.stringify(keys); })()"
)
TEXT_JS = "(document.body?.innerText || '')"
MAIN_JS = "(document.querySelector('main')?.innerText || '')"
# The window's own menu bar (Linux and Windows draw it in the page).
MENU = ("文件", "编辑", "视图", "帮助")
MENU_JS = ("JSON.stringify([...document.querySelectorAll('button')].filter((b) => b.getClientRects().length > 0)"
           ".map((b) => b.getAttribute('aria-label')).filter((l) => %s.includes(l)))" % json.dumps(list(MENU)))
CJK = re.compile(r"[一-鿿]")
# Centre of the profile menu's button (the sidebar's Settings), in either
# language and layout.
PROFILE_BUTTON_JS = ("(() => { const b = [...document.querySelectorAll('button')].find((b) =>"
                     " ['打开个人资料菜单', 'Open profile menu'].includes(b.getAttribute('aria-label'))"
                     " && b.getClientRects().length > 0); if (!b) return null; const r = b.getBoundingClientRect();"
                     " return [r.x + r.width / 2, r.y + r.height / 2]; })()")
# Texts of Settings, English (control) and Chinese.
UI = {
    "en": {"browser": "Browser", "computer": "Computer use", "levels": "Available reasoning levels",
           "persistent": "Persistent mode", "disabled": "Disabled by your organization or unavailable in your region",
           "back": "Back to app"},
    "zh": {"browser": "浏览器", "computer": "电脑操控", "levels": "可用推理级别", "persistent": "持续模式",
           "disabled": "已被你的组织停用，或在你所在地区不可用", "back": "返回应用"},
}


def app_args(block):
    """SUPERBA_APP_ARGS of the run, with the flag host sent to a dead proxy."""
    if not block:
        return BASE_ARGS
    pac = f'function FindProxyForURL(u,h){{return h=="{FLAG_HOST}"?"PROXY 127.0.0.1:9":"DIRECT";}}'
    return f"{BASE_ARGS} --proxy-pac-url=data:application/x-ns-proxy-autoconfig;base64,{base64.b64encode(pac.encode()).decode()}"


def page_json(run, js):
    raw = acall(_with_cdp(run, lambda c: c.eval(js)))
    return json.loads(raw) if raw else None


def page_text(run, js=TEXT_JS):
    return acall(_with_cdp(run, lambda c: c.eval(js))) or ""


def relaunch(run, c, label, block):
    main0, _ = app_procs(run)
    res = spb_stream(run, "launch", "--restart", "--yes", label=label, extra_env={"SUPERBA_APP_ARGS": app_args(block)})
    main, servers = infra.wait_for(
        f"relaunched app ({label})", lambda: (lambda r: r if r[0] and r[0] != main0 and r[1] else None)(app_procs(run)), 120)
    infra.wait_for(f"renderer ready ({label})", lambda: (lambda x: x if x["composer"] else None)(probe(run)), 90)
    time.sleep(6)
    c.ok(res["rc"] == 0, f"spb launch --restart ({label}{', flag host blocked' if block else ''}): main {main0} -> {main}, "
         f"app-servers {servers} [{res['log']}]")


def clear_flag_cache(run, c):
    removed = acall(_with_cdp(run, lambda cc: cc.eval(CLEAR_CACHE_JS)))
    c.info(f"flag values the app cached, removed before the relaunch: {removed}")


def spb_out(run, c, *args):
    r = run.spb(*args, label="s28 " + " ".join(args))
    c.ok(r["rc"] == 0, f"spb {' '.join(args)}: {r['out'].strip()[:240]}")
    return r["out"]


def flags(run):
    return page_json(run, FLAGS_JS) or {}


def ocr_text(png, lang, top=None):
    """Text tesseract reads on a screenshot (whitespace removed); with `top`,
    only that many pixels from the top, twice the size."""
    src = str(png)
    if top:
        from PIL import Image

        src = str(png) + ".top.png"
        with Image.open(png) as img:
            img.crop((0, 0, img.width, top)).resize((img.width * 2, top * 2), Image.LANCZOS).save(src)
    try:
        r = subprocess.run(["tesseract", src, "-", "-l", lang, "--psm", "11"], capture_output=True, text=True, timeout=120)
    finally:
        if top:
            Path(src).unlink(missing_ok=True)
    return re.sub(r"\s+", "", r.stdout)


def launch_log(run):
    try:
        return (run.data_dir / "logs" / "app-launch.log").read_text(errors="replace")
    except OSError:
        return ""


def settings_pages(run, lang, tag):
    """Settings › General, Browser and Computer use: their texts, with a
    screenshot of each."""
    ui = UI[lang]

    async def open_settings(cc):
        # The profile menu (a Radix menu, opened by a real click on its
        # button), then its Settings item, found by its shortcut (Ctrl+,).
        pos = await cc.eval(PROFILE_BUTTON_JS)
        if pos:
            await cc.click_xy(*pos)
        await asyncio.sleep(1.0)
        await cc.click_on_text("Ctrl+", exact=False)
        await asyncio.sleep(2.5)
        return await cc.eval(MAIN_JS)

    general = infra.wait_for("Settings open", lambda: (lambda t: t if ui["computer"] in page_text(run) and t else None)(
        acall(_with_cdp(run, open_settings))), 30, 2)
    pages = {"general": (general, shot(run, f"s28-{tag}-settings"))}
    for key in ("browser", "computer"):
        acall(_with_cdp(run, lambda cc: cc.click_on_text(ui[key])))
        time.sleep(2)
        pages[key] = (page_text(run, MAIN_JS), shot(run, f"s28-{tag}-settings-{key}"))
    acall(_with_cdp(run, lambda cc: cc.click_on_text(ui["back"])))
    time.sleep(2)
    return pages


@scenario("s28")
def s28(run):
    c = Check()
    run.d["ui_locale"] = "zh-CN"
    run.save()
    try:
        _s28(run, c)
    finally:
        run.d.pop("ui_locale", None)
        run.save()
        run.spb("app", "language", "auto", label="s28 cleanup language")
        run.spb("app", "features", "on", label="s28 cleanup features")
        try:
            relaunch(run, c, "s28-relaunch-back", block=False)
            c.info("the app again in English with the flag service reachable: "
                   + json.dumps({k: v for k, v in flags(run).items() if k in ("status", "unlisted")}))
        except Exception as e:  # noqa: BLE001
            c.info(f"relaunch at the end: {e!r}")
    finish(run, "s28", c)


def _s28(run, c):
    out = spb_out(run, c, "app", "language")
    c.ok(": auto" in out or "：自动" in out, "the language setting starts on auto")
    out = spb_out(run, c, "app", "features")
    c.ok(": on" in out or "：开" in out, "the features setting starts on")

    # Control: both settings off, the flag service unreachable, no cached values.
    spb_out(run, c, "app", "language", "app")
    spb_out(run, c, "app", "features", "off")
    clear_flag_cache(run, c)
    relaunch(run, c, "s28-relaunch-off", block=True)
    gates = flags(run).get("gates") or {}
    c.ok(len(gates) == len(GATES) and all(v == [False, "NoValues"] for v in gates.values()),
         f"settings off: every listed flag reads off without values: {json.dumps(gates)}")
    text = page_text(run)
    png = shot(run, "s28-off-window")
    c.ok(len(CJK.findall(text)) < 5 and "New chat" in text,
         f"settings off: the window is English ({len(CJK.findall(text))} CJK characters) [{png}]")
    log = launch_log(run)
    c.ok("bundled_plugins_reconcile_skipped_features_unavailable" in log and "bundled_plugins_reconcile_started" not in log,
         "settings off: the main process gets no feature list and skips the bundled plugins (app-launch.log)")
    pages = settings_pages(run, "en", "off")
    en = UI["en"]
    c.ok(en["disabled"] in pages["browser"][0]
         and en["disabled"] in pages["computer"][0],
         f"settings off: Browser and Google Chrome read \"{en['disabled']}\" "
         f"[{pages['browser'][1]}, {pages['computer'][1]}]")

    # Both on (language auto with Superba in Chinese).
    spb_out(run, c, "app", "language", "auto")
    spb_out(run, c, "app", "features", "on")
    clear_flag_cache(run, c)
    relaunch(run, c, "s28-relaunch-on", block=True)
    f = flags(run)
    gates = f.get("gates") or {}
    c.ok((f.get("unlisted") or [None, None])[1] == "NoValues",
         f"the flag service sent nothing: an unlisted flag reads {f.get('unlisted')} (client {f.get('status')}, "
         f"sign-in {f.get('auth')})")
    c.ok(all(gates.get(g) == [True, "Superba:Recognized"] for g in GATES if g not in DROPPED),
         "the listed flags read on through Superba's override: " + ", ".join(f"{GATES[g]} {gates.get(g)}" for g in GATES))
    st = page_json(run, STATE_JS) or {}
    lang = st.get("language") or {}
    c.ok(lang.get("forced", 0) > 0 and lang.get("locale") == "zh-CN" and (st.get("statsig") or {}).get("clients", 0) >= 1,
         f"page state: language {json.dumps(lang)}, statsig {json.dumps(st.get('statsig'))}, patched {json.dumps(st.get('patched'))}")

    text = page_text(run)
    png = shot(run, "s28-zh-window")
    ocr = ocr_text(run.out / png, "chi_sim")
    c.ok(len(CJK.findall(text)) >= 20 and "新聊天" in text and "新聊天" in ocr,
         f"the window is in Simplified Chinese: {len(CJK.findall(text))} CJK characters in its text, 新聊天 in the text "
         f"and in the OCR of the screenshot [{png}]")
    menu = page_json(run, MENU_JS) or []
    strip = ocr_text(run.out / png, "chi_sim", top=40)
    c.ok(menu[:4] == list(MENU) and all(w in strip for w in MENU),
         f"its menu bar reads {' '.join(MENU)}: buttons {menu}, OCR of the top strip {strip[:60]!r}")
    c.info(f"screen: [{xshot(run, 's28-zh-screen', size=(1440, 960))}]")

    log = launch_log(run)
    c.ok("bundled_plugins_reconcile_started" in log,
         "the window told the main process its features: it reconciles the bundled plugins (app-launch.log)")
    if "is reserved and cannot be added from this source" in log:
        c.info("the bundled marketplace is refused in this harness (the home is a symlink; Codex compares the "
               "canonical marketplace path with the uncanonical home), so the Browser plugin stays uninstalled here")

    pages = settings_pages(run, "zh", "on")
    zh = UI["zh"]
    general = pages["general"][0]
    c.ok(zh["levels"] in general and zh["persistent"] in general,
         f"General lists {zh['levels']} and {zh['persistent']} [{pages['general'][1]}]")
    c.ok("自动检测" in general, "the app's own App language setting stays on 自动检测 (nothing written)")
    c.ok("允许 ChatGPT 控制内置浏览器" in pages["browser"][0] and zh["disabled"] not in pages["browser"][0],
         f"Settings › {zh['browser']} offers the Browser plugin (允许 ChatGPT 控制内置浏览器), not disabled [{pages['browser'][1]}]")
    c.ok("Google Chrome" in pages["computer"][0] and zh["disabled"] not in pages["computer"][0],
         f"Settings › {zh['computer']} offers Google Chrome (its extension), not disabled [{pages['computer'][1]}]")
