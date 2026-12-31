# Changelog

All notable changes to Superba are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/): later releases increment the patch
number; the minor number changes only for breaking changes.

## [0.1.2-alpha.19] - 2026-12-31

### Fixed
- The Ultra reasoning effort in ChatGPT with an API key where the app's feature flags (`ab.chatgpt.com`) cannot be loaded, as from mainland China: the effort menu and Settings › General › Available reasoning levels (可用推理级别) ended at Max. The app keeps Ultra behind a flag of its own, which Superba did not read as on together with the others (ChatGPT browser and Computer Use with API keys, on by default). A value the service did send still stands. The app must be opened by Superba.

## [0.1.2-alpha.18] - 2026-12-30

### Added
- WebSocket can be turned off per provider (provider → Connection → WebSocket, or `spb profile edit <id> --websocket off`; #54), for relays that accept the WebSocket but do not pass its requests on. It works through the local router, which then refuses the handshake so that Codex uses HTTP at once. Connected directly it has no effect: Codex always tries WebSocket with its built-in provider and ignores `supports_websockets` there.
- The API-key speed menu (Fast) also works in Codex sessions on SSH hosts (#55, #56 by @cxwqs). Which speeds are offered still depends on the host's own model list.

### Changed
- On Windows without a graphics card's driver, where the window is drawn by the CPU, a window in the background reads the overview every 20 seconds instead of 5 (#57 by @04wyt).

### Fixed
- Old `model_context_window` and `model_auto_compact_token_limit` lines at the top of `config.toml` no longer override the model catalog or the local router, which left the Models page at "pending" after every apply (#43, #50 by @77ww5). The switch preview lists their removal; restoring the original configuration puts them back.

## [0.1.2-alpha.17] - 2026-12-29

### Added
- Dictation through the local router: with a Krill provider that uses a personal access token, the microphone button of ChatGPT (and Codex's own audio transcripts) is transcribed by the relay, free of charge, on every line. Until now the router answered it 404.
- Video understanding through the local router, for the same providers: Codex uploads the local MP4 or WebM file a tool asks for and looks at it (a relay that offers Video Understanding is needed). Like Sound it does not work over the domestic fast line (国内极速); its requests use the CDN line of the same relay.
  With an API key instead of a personal access token, turn on "Video understanding tools" (Codex settings → MCP; `spb settings set superba.video_tools=true`): Superba writes the relay's video tools into `config.toml` as the MCP server `krill_video` of the local router, without a key, at the next switch. Off by default.
- Voice over a WebSocket through the local router: OpenAI Realtime clients can use `ws://127.0.0.1:<port>/v1/realtime?model=gpt-realtime-2` with the router token, and so can programs that start a Codex app-server voice session with the `websocket` transport (`[realtime] version = "v2"`, `experimental_realtime_ws_model = "gpt-realtime-2"`). The voice buttons of ChatGPT and of the Codex terminal do not use it: they only make WebRTC calls (checked in ChatGPT 26.1218 and Codex 0.180.0), which the relay does not offer.
- Interface font (Superba → Appearance): pick an installed font instead of the bundled one. Code keeps its monospaced font.

### Changed
- Codex settings catalog: Codex 0.181.0-alpha.34 replaces 0.181.0-alpha.15 (one new setting, the "show in file manager" shortcut of the terminal's sidebar), with its Chinese text. The desktop app list has 26.1218.102019; the speed menu and predictions work on it unchanged.

## [0.1.2-alpha.16] - 2026-12-24

### Added
- The Sound app of a Krill relay in Codex, through the local router. It needs a relay that offers Sound, a Krill provider that uses a personal access token (Providers → Connection → Auth) and router mode. Codex sends its hosted apps server no credential outside chatgpt.com; the router adds the Krill provider's own key. A sound is asked for once: when the answer is lost, Codex is told to look at the list of generations instead of generating it again. With a relay without Sound nothing changes. Sound does not work over the domestic fast line (国内极速), so its requests use the CDN line of the same relay instead; model traffic stays on your line.

### Changed
- Codex settings catalog up to Codex 0.180.0 and the 0.181.0-alpha.15 prerelease, and the Codex bundled in ChatGPT 26.1218 (0.180.0-alpha.5.1) is in it (catalog serial 52, feeds serial 27). New are the history and notes tools (`tools.history`, `tools.notes`), several named sign-ins for a provider's gateway (`model_providers.<name>.gateway_oauth.<name>`), three TUI keys (back, forward, toggle case) and eleven feature flags, all with Chinese names and explanations.
- A provider that uses a personal access token keeps it through the local router. Until now router mode used an API key for it. ChatGPT then signs in to the router, over TLS with a certificate only Codex trusts (`CODEX_CA_CERTIFICATE`; your own certificates in that variable are kept, and the variable is restored when you leave this mode). Such a provider restarts ChatGPT once at its next switch. WSL and remote hosts still use the API key.

### Known issues
- In a ChatGPT chat a generated sound is a download link: the app shows its audio player only for files on this computer. The step reads "Generate audio" without the Sound name or icon; Settings → Plugins shows both. Checked on Linux only.

## [0.1.2-alpha.15] - 2026-12-19

0.1.2-alpha.13 and 0.1.2-alpha.14 were not published on their own; this release also brings their changes (below).

### Fixed
- ChatGPT 26.1215: the speed menu (Fast, the lightning bolt) was gone again with an API key, and so were message predictions. App 26.1215 writes the composer hook's default host as `"local"` instead of a variable, and its app-server request client takes one more parameter (`deleteCloudThread`), so Superba no longer recognized either place and left the speed menu and predictions unchanged ("ui_access: 0 matches", "prediction_client: 0 matches"). Superba now reads both forms; a build planned before is planned again at the next start of ChatGPT from Superba (plan version 8). Translations and the browser and Computer Use features were not affected.
- Checked with app 26.1215.22330 on Linux: the renderer plans with nothing skipped, and in the app's window every patched module registers (the composer hook, the four speed gates and the speed per model, predictions, translations, the Statsig client). Run in Node, the patched composer hook gives the local host its speed tiers with an API key, as with a ChatGPT sign-in, and a remote host keeps the app's own answer. 26.1212.21740 still plans with nothing skipped. The Windows and macOS packages were not checked.

## [0.1.2-alpha.14] - 2026-12-18

0.1.2-alpha.13 was not published on its own; this release also brings its changes (below).

### Changed
- Codex settings catalog up to Codex 0.179.0 and the 0.180.0-alpha.5 prerelease, and the Codex bundled in ChatGPT 26.1215 (0.179.0-alpha.5.1) is in it (catalog serial 49, feeds serial 26). New are where generated images are saved (`tools.image_generation.storage`: under `CODEX_HOME` or in the working directory), OpenTelemetry resource attributes (`otel.resource_attributes`), the split between the two shadow-review variants of Guardian v3 and the TUI's 2026 recap flag; the feature flags `mcp_direct_call_mixed_output` and `rollout_image_blobs` are new too. `external_agent_memory_import`, `incremental_exec_tools` and `statsig_gates` are now stable and on by default; `defer_environment_context`, `analytics_plan_history` and `incremental_tools_legacy_gcp` are removed, and their explanations say so. All 1271 settings and feature flags have current Chinese names and explanations, none missing or stale. The app builds feed lists ChatGPT 26.1215.22330 and four macOS-only 26.1212 builds; there are no new models. Codex 0.180.0-alpha.1, 0.179.0-alpha.1 and 0.177.2 still have no GitHub release and stay left out. The scheduled catalog update works again: Codex 0.180.0-alpha.5's `statsig_gates` default and the app's RPM metadata, now compressed with zstd, had stopped it.

### Fixed
- After a switch to a personal access token (PAT), Codex in a terminal that was already open showed its sign-in screen (Welcome to Codex / Sign in with ChatGPT), also after quitting every Codex process and starting it again in the same window. With a token, Codex checks it at the auth address in `CODEX_AUTHAPI_BASE_URL` and reads that only from its environment: a terminal opened before the switch never had the variable, and without it Codex asks OpenAI's own server, which does not know the token. Superba wrote the variable only for new terminals.
- On macOS and Linux, terminals now follow the variable at their next prompt: the Superba block in `~/.bashrc`, `~/.zshenv`, `~/.profile` and fish's `conf.d/superba.fish` also re-reads a small file Superba keeps with the current value (bash, zsh, sh, fish). This works for terminals opened after the first switch with this version; terminals that are open during that switch still need a new window, and the switch says so. A value set by hand with `export` in a terminal is left alone, and switching back to an API key removes the variable from terminals the same way. The block stays after a switch back to an API key and is removed with the rest by `spb uninstall` or restoring the original files. A Codex that is already running keeps its environment and has to be started again.
- Windows has no such hook: a switch to a token now says that terminals and editors that are open do not have the variable and gives the PowerShell line to set it in an open window.
- The switch preview no longer says that Codex in open terminals "uses the new line after it is reopened" when switching to a token, which was not true for that same window. The overview warns when running Codex processes were started without the variable, and `spb doctor` checks the terminal it runs in and gives the command to fix it.
- Checked on Linux: the Superba block as written by a switch, sourced by real bash, sh and zsh shells (fish 4.0.2 in a container), follows a switch to a token, a change of line, a switch back to an API key, a value exported by hand and a value inherited from the parent; codex-cli 0.178.0 with a token signs in with the variable set and shows the sign-in screen without it or when the auth address fails. Not checked on macOS or Windows, and not with the desktop app.

## [0.1.2-alpha.13] - 2026-12-16

### Fixed
- Computers with only the Codex CLI, without the ChatGPT desktop app: settings that need a model catalog file blocked every switch with "no ChatGPT desktop app was found to build the model catalog for" (没有找到可用来生成模型目录的 ChatGPT 桌面 app). These are per-model settings (`spb models set … --context`), the provider's models in the picker (`spb models picker on`) and Ultrafast. Superba built the file only for the Codex inside the app. Without an app it now builds and checks it with the `codex` a terminal runs, wherever that is on the PATH. With mixed models (`spb models mode extended`) the file is written too, instead of a warning at every switch.
- Without the app, its speed menu no longer asks for a catalog file: a Krill provider switches without the warning to install ChatGPT, and the CLI keeps Codex's own model list unless another setting needs the file.
- A catalog file made for the CLI is checked again after `codex` was updated, when Superba starts or an `spb` command that changes something runs: a file the new version refuses is rebuilt, or left out when that fails, so Codex can still start.
- With the app installed nothing changes; an app found without its own Codex still blocks the switch and says so. When neither the app nor a `codex` command is found, the message now names both.
- Checked on Linux: without the app, with Codex 0.171.0 updated to 0.177.1 in the fourth PATH folder and a local test site: per-model settings, the provider's models in the picker, Ultrafast, mixed models, a damaged file rebuilt at start-up, the message without any Codex, and a `codex exec` turn with a model only the site has; with ChatGPT 26.1123.92249, switching, a custom site, the router, per-model settings, speed tiers and a pinned Codex. Not yet on macOS or Windows.

## [0.1.2-alpha.12] - 2026-12-15

### Changed
- Codex settings catalog up to the Codex 0.179.0-alpha.2 prerelease, and the Codex bundled in ChatGPT 26.1212 (0.178.0-alpha.5) stays in it (catalog serial 46, feeds serial 25). New are `tui.close_command_center_on_chat_switch` (closes the `/agents` sidebar once the chosen chat is shown) and the key binding `tui.keymap.global.hide_all_sidebars`; the feature `tui_multi_backend` (local and Cloud tasks side by side) is now stable and on by default, and its explanation says so. All 1259 settings and feature flags have current Chinese names and explanations, none missing or stale. The app builds feed lists ChatGPT 26.1209.32027 (macOS), 26.1209.41427 (Codex 0.177.4) and 26.1212.21740. There is no new stable Codex since 0.177.4; Codex 0.180.0-alpha.1, 0.179.0-alpha.1, 0.178.0-alpha.5.2 and 0.177.2 have no GitHub release and stay left out.

### Fixed
- ChatGPT 26.1212: the speed menu (Fast, the lightning bolt) with an API key is back, and with it forced message predictions and the app's translations (ChatGPT in Simplified Chinese), which the same app update had turned off. App 26.1212 writes the calls between its own modules differently, moved the sign-in check of the composer into a function of its own, and stores the window's services in another module, so Superba no longer recognized those places and left them unchanged. Superba now reads both the old and the new form; a build planned before is planned again at the next start of ChatGPT from Superba. The browser and Computer Use features, hot switches and quitting ChatGPT from Superba were not affected.
- ChatGPT 26.1212 also remembers a speed per model and brings it back when you switch models in the composer, but only for ChatGPT sign-ins; with an API key it would have gone back to Standard. Superba makes it work with an API key too. The new Speed row in the app's Settings › General shows with an API key as well; the app's settings search does not find it yet.
- Message predictions through the local router with ChatGPT 26.1212 (Codex 0.178.0-alpha.5) and a provider that refuses WebSocket connections: no suggestion appeared, because the router accepted the prediction's WebSocket connection and closed it at the first message, and Codex does not try a prediction again. Once every line of the router's members has refused WebSocket, the router now says so when Codex connects, and Codex uses HTTP at once.
- Checked with app 26.1212.21740 and an API key on Linux: the composer offers Standard, Fast and Ultrafast, a new chat after `spb speed fast` is sent with Fast, a model's speed comes back after switching models, predictions show and Tab accepts them (directly and through the router), the window and its menu bar are in Chinese with the flag service blocked, and hot switches take about 8 seconds. The macOS package's window code was planned too and every check matched, but it was not run; the Windows package was not checked. 26.1209.41427 still matches every check.

## [0.1.2-alpha.11] - 2026-12-15

### Added
- ChatGPT in Simplified Chinese with an API key. The app shows its translations only when its feature flags (Statsig, `ab.chatgpt.com`) say so; where that service cannot be reached, as from mainland China, an API-key session stays English, and Settings › General › App language does nothing. The app opened by Superba with an API key now turns its translations on and shows the language chosen in Superba › Settings › General › ChatGPT language with API keys (API Key 下的 ChatGPT 界面语言), also `spb app language auto|zh-CN|en|app`: Auto (the default) is Simplified Chinese when Superba itself is in Chinese (like the stats line) and otherwise the app's own choice (its App language setting, else the system language); 简体中文 and English choose; Off leaves the app alone. The app's own App language setting, when not on auto-detect, wins. Menus, settings and dialogs follow, the Linux menu bar included. Nothing is written into the app's settings.
- ChatGPT's browser features with an API key (ChatGPT browser and Computer Use with API keys, API Key 下的 ChatGPT 浏览器和电脑操控, `spb app features on|off`, default on). When the app's feature flags cannot be loaded, Settings › Browser and Settings › Computer use › Google Chrome say "Disabled by your organization or unavailable in your region", Computer Use is off, Settings › General has no reasoning levels or persistent mode, and the app installs none of its bundled plugins, so the model cannot use the in-app browser (the pane itself still opens pages). The app opened by Superba with an API key now reads those five flags as on while the service sent no values, which is what the service sends an API-key user when it can be reached; any value it did send stands. Checked on Linux with app 26.1209.41427 and the service blocked: the Browser plugin installed itself and a model turn drove the in-app browser to a local page and read the heading its script wrote. Computer Use is offered by the app on macOS and Windows only and was not tried there; Chrome control needs the app's Chrome extension and was not tried.
- Both are patched into the app's window like the speed menu: found in the app's code when Superba plans the build (plans checked on app 26.1123 and 26.1209.41427), left out on builds where the code differs, never for a ChatGPT sign-in or a personal access token, and off in safe mode.

## [0.1.2-alpha.10] - 2026-12-13

### Added
- Codex settings page, Common list (常用), right after the goal token budget: 持续模式时间上限 (persistent mode time limit) and 到时间后续期 (renew when the time is up), also as `spb settings set superba.persistent_turn_budget.hours 48` and `spb settings set superba.persistent_turn_budget.renew false`. The time limit is the time budget per turn of persistent mode (reasoning effort Persistent), in hours from 1 to 720; unset, the model's own budget applies (24 hours for GPT-6.3 Astra). With renewal on (the default, as in Codex), once half the time has passed the model's next request moves the deadline to that moment plus the whole limit; off, the deadline stays at the turn's start plus the limit. Codex only tells the model the deadline: it does not stop the turn when the deadline passes. Both are stored with the provider, like its other settings, and used when Superba writes the model catalog, so they apply to providers Superba writes one for (API-key providers) and need Codex 0.177.0-alpha.4 or later (the ChatGPT app 26.1209.22210 bundles 0.177.1); the entries are left out of the Common list while a local Codex is older. Currently only GPT-6.3 Astra has a time budget. A changed limit on its own makes Superba write a catalog file with the models Codex lists anyway (with an API key, its bundled ones); if that file cannot be made, the switch goes on without it and says so.

### Changed
- Codex settings catalog up to Codex 0.177.4 and the 0.178.0-alpha.5 prerelease, with 0.177.3 (catalog serial 45, feeds serial 24). 0.177.3 and 0.177.4 add no settings; 0.178.0-alpha.5 adds `skills.catalog_layout` (whether the model sees the skills list one skill per line or grouped by plugin) and the feature flag `chatgpt_account_switching` (several saved ChatGPT logins, under development). The official text of `thread_unload_delay_secs` changed, and its explanation now says that from 0.178.0-alpha.5 an idle sub-agent thread with only automatic progress subscriptions is unloaded too. Explanations that cited 0.178.0-alpha.3, which the catalog no longer contains, cite 0.177.4 and 0.178.0-alpha.5 instead. All 1257 settings and feature flags have current Chinese names and explanations, none missing or stale. The model list now comes from Codex 0.177.4, which bundles GPT-6.3 Astra (the same entry Superba already listed) and calls GPT-6.2 Astra the previous generation; the Codex releases feed adds 0.177.3 and 0.177.4 with their package checksums. Codex 0.177.2 and 0.179.0-alpha.1 still have no GitHub release and stay left out.

### Fixed
- GPT-6.3 Astra in persistent mode had no time budget on Codex before 0.177.2 (for example the 0.177.1 that ChatGPT 26.1209.22210 bundles): Codex bundles the model only from 0.177.2 on, and the catalog entry Superba wrote for it carried no budget, so the model was never told a deadline. Superba's model list now carries the budget Codex bundles from 0.177.2 on (24 hours, renewed after 12; read from Codex 0.177.4) and adds it to the entries it writes for Codex 0.177.0-alpha.4 and later; Codex's own entries keep theirs (feeds serial 24, catalog serial 45). Checked with `codex debug models` and Superba's catalog file on Codex 0.177.1 and 0.177.4 (the budget is loaded, tier-suffix copy included) and 0.174.0 (the file loads without it).

## [0.1.2-alpha.9] - 2026-12-12

### Fixed
- ChatGPT 26.1123 with an API key (GitHub PR #41 by 90ji): Settings no longer goes blank or freezes the window. While Settings was open, the app kept trying to connect to its cloud host for durable threads, which needs a ChatGPT sign-in. Each attempt failed at once ("Sign in to ChatGPT to start a durable thread.") and made the window ask again, hundreds of times a second, so pages such as Personalization (个性化) and Configuration (配置) stayed empty for a while. Superba now answers that one question in the window itself while ChatGPT is signed in with an API key, so the host is not contacted. Other hosts, the official login and personal access tokens are unchanged, and nothing is saved in the app's settings. ChatGPT 26.1201 and later no longer have the loop, and Superba leaves them alone. Checked on Linux with 26.1123.92249 (before: more than 10,000 attempts in two minutes after opening Settings; after: only the app's own three at start-up, and the pages show at once) and 26.1209.22210; not yet on macOS or Windows.

## [0.1.2-alpha.8] - 2026-12-12

### Added
- Prompts page (提示词) under Codex, and `spb prompt`: edit Codex's developer instructions and your global AGENTS.md without opening files. Developer instructions (`developer_instructions`) belong to a provider like its other Codex settings: Save stores them in the provider and, when it is the applied one, previews and applies the switch that writes `config.toml`; Codex CLI conversations started afterwards use them. The ChatGPT app sets its own developer instructions for its conversations, so for the app use AGENTS.md: Superba writes `~/.codex/AGENTS.md` (or the one under `CODEX_HOME`) at once, after keeping an encrypted backup of the previous file, and Codex reads it again before each request, so open conversations use it from their next message without restarting ChatGPT. Clear removes the instructions or deletes the file instead of leaving them empty; Backups puts an earlier AGENTS.md back. The page says when `AGENTS.override.md` hides AGENTS.md, compares the size with `project_doc_max_bytes`, keeps your text when the file changed on disk meanwhile, and does not write through a link. On the command line: `spb prompt show`, `spb prompt set developer|agents [--file PATH]` (otherwise stdin), `spb prompt clear developer|agents`, `spb prompt backups` and `spb prompt restore ID`. AGENTS.md is this computer's; remote hosts and WSL distributions keep their own.
- GPT-6.3 Astra: listed (with its reasoning efforts, Persistent included, the Fast tier and audio input) for providers that do not list their models, and priced on the Usage page ($8 / cached $0.40 / $40 per 1M tokens standard; Fast $16 / $0.80 / $80, above 272K input tokens $32 / $1.60 / $120). With Krill it appears in ChatGPT once Krill lists it; switch again (or restart ChatGPT from Superba) to refresh the list.

### Changed
- Codex settings catalog up to Codex 0.177.1 and the 0.178.0-alpha.3 prerelease, with 0.174.0, 0.175.0, 0.176.0, 0.176.1, 0.177.0 and the Codex bundled in ChatGPT 26.1201 (0.174.0-alpha.17), 26.1204 (0.176.0-alpha.10) and 26.1209 (0.177.0-alpha.2.1) (catalog serial 41, feeds serial 22). All 1255 settings and feature flags have current Chinese names and explanations, none missing or stale; new ones include `tui.keymap.chat.scroll_up` / `scroll_down`, the Vim keys `X`, `P` and `S`, `mcp_oauth_credentials_store = "disabled"`, the `gateway` OpenTelemetry exporters, `model_providers.<name>.gateway_oauth.openai_delivery` and the features `config_tools`, `model_catalog_lookup`, `defer_environment_context`, `prefer_search_mcp` and `tui_dots`. Entries whose stage or default changed upstream (`command_sessions_world_state`, `model_catalog_in_context`, `omit_skill_descriptions`, `tui_extensions_statusline`, `tui_multi_backend`) or whose official text changed (Guardian V2's elastic budgets, `tui.alternate_screen`, `plugins.<name>.mcp_servers.<name>.enabled`) were revised, and explanations no longer cite prereleases the catalog does not contain. The app builds feed lists ChatGPT 26.1209.22210 (Windows Store 26.1209.2770.0) and the Codex each build since 26.1123 bundles. Codex 0.177.2 and 0.179.0-alpha.1 are left out until their GitHub releases are published (their release builds failed or were cancelled).

### Fixed
- ChatGPT 26.1209: the speed menu (Fast) with an API key and forced message predictions are back. App 26.1209 moved one small module, the one that stores the app's services for the window, into the code the window starts with, which Superba could not read; because that module is one of those it changes for predictions, Superba planned nothing at all for the build, and the log said "page patches: none in this window" with "cannot split webview/assets/348410….js". Superba now reads that code too and never changes a module in it (the app runs those modules without the step where Superba swaps them in); a check found only there is left out on its own instead of turning off every change. For predictions it now changes the window's start-up call that stores the services instead of that module, and it accepts the new name 26.1209 gives the window's connection to its Codex core. Since app 26.1201 the "Show predictions" row in Settings was hidden with an API key (the app writes that check differently); it shows again. A build planned before is planned again at the next start of ChatGPT from Superba. Checked on app 26.1201.41126, 26.1204.51411, 26.1209.21055, 26.1209.21633 and 26.1209.22210 on Linux, and the first four on macOS too: every check matched; 26.1123.92249 and 26.1111.21308 still match every check. In a running window of app 26.1209.22210 on Linux, the speed menu has Fast with an API key (it is on after `spb speed fast`, and a new chat is sent with it), and predictions show and are accepted with Tab, directly and through the router.
- ChatGPT 26.1209: hot switches work again. App 26.1209 no longer accepts the message Superba sent to restart its Codex core (the app answers that "codex-app-server-restart" is not implemented), so every hot switch (a switch of provider, line, model, speed or settings, and turning the router on or off) waited 30 seconds for a new core that never came and then offered a full restart of ChatGPT ("The Codex core could not be restarted in place"); with `--yes` ChatGPT was closed and opened again. Superba still sends that message first and, when the app answers that it does not handle it, restarts the core the way the app's own window does in 26.1209; older apps keep the message. The switch then checks the new core, makes the window read the configuration again and rolls back or offers the full restart when something fails, as before. On app 26.1209.22210 (Codex 0.177.1) on Linux, a hot switch now takes about 8 seconds instead of over a minute, the open conversation continues on the new line, and a new chat right after a switch of model and speed uses the new model with Fast; 26.1123.92249 works as before.
- ChatGPT 26.1209 on Windows: quitting ChatGPT from Superba (before a full restart, an update or a data move) asks the app to quit the way its own menu does again. App 26.1209 ignores the quit message Superba sent, so Superba waited for an app that never quit and then had to end it, where you allowed that. Superba now asks through the app's own quit and keeps the message for older apps. Checked in the app's window on Linux (26.1209.22210 and 26.1123.92249); not yet on Windows.
- ChatGPT 26.1201 and later: Superba could talk to the floating pet's window instead of the main window. The app now opens its main window with an extra setting in the address, so Superba no longer recognized it, and it did not recognize the pet window either, because the app writes that window's address in an encoded form. Superba now picks the window opened without a route and reads the encoded address.
- Usage page: GPT-6.2 Astra requests in the Fast tier are priced at OpenAI's Fast rates ($16 / cached $0.80 / $80 per 1M tokens, above 272K input tokens $32 / $1.60 / $120) instead of at the standard rates.

## [0.1.2-alpha.7] - 2026-12-03

### Added
- PAT mode is back as an option: a Krill provider can use its key as a personal access token instead of an API key (Providers → Connection → Auth, or `spb switch --auth pat` / `spb profile edit ID --auth pat`). API key stays the default. With a token, ChatGPT signs in to your Krill account and offers its own image generation, Fast and message predictions. Switching between an API key and a token restarts ChatGPT (it signs in to the account at its start); conversations, projects and archived chats stay, and the open conversation continues with its history. ChatGPT 26.1123 confirms the token's account, so a message sent while a reply is running goes through as usual (26.1106 failed it with "Account is not confirmed", which is why 0.1.1-alpha.16 removed the mode). The token is used for Codex on this computer when it connects directly, terminals included (`CODEX_AUTHAPI_BASE_URL` is set again for them); through the router, in WSL and on remote hosts the key stays an API key, and the switch preview says so. Before switching, Superba checks that the line signs the token in (whoami); a line that refuses it blocks the switch. Profiles saved with PAT by 0.1.1-alpha.15 or earlier keep using an API key until you choose PAT again.

### Fixed
- ChatGPT 26.1123: after a hot switch, new conversations use the new model and speed. The app keeps what its Codex core reported about the configuration, including the model and speed a new conversation starts with, for five minutes, so new conversations after a switch were sent with the model, service tier and context window of before (for example a mapped model name or a context override of the provider switched to). Superba now makes the window read the configuration and the model list again from the new core, and the switch finishes once the window has them; a hot switch may take a few seconds longer while the new core starts.

## [0.1.2-alpha.6] - 2026-12-03

### Changed
- Codex settings catalog up to Codex 0.175.0-alpha.14, with 0.173.0 and the 0.173.0-alpha.4.1 bundled in ChatGPT 26.1123 (catalog serial 37, feeds serial 18). All 1226 settings and feature flags have current Chinese names and explanations; new ones include `tui.max_conversation_width`, `tui.default_cloud_environments`, `model_providers.<name>.usage_url`, `mcp_servers.<name>.http_headers_helper_env_vars` and Guardian V3's `housekeeper.batch_limit`, and three whose upstream text changed were revised. The app builds feed lists ChatGPT 26.1123.92249 (Windows Store 26.1123.12889.0) with its bundled Codex.

### Fixed
- ChatGPT 26.1123: the speed menu (Fast) with an API key and forced message predictions are back. App 26.1123 moved its window's code out of `app.asar` into a separate `webview.asar` next to it, so Superba found none of the checks it changes and planned nothing for that build (the log said "page patches: none in this window", with "ui_access: 0 matches, requirements: 0 matches, …"). Superba now reads the window's code from `webview.asar` when the app has one, and from `app.asar` as before otherwise. Checked on app 26.1123.92249 (Linux): every check matched, and in the app's window the speed menu and prediction modules were swapped at start-up.
- ChatGPT 26.1123: Superba recognises the app's Codex core again. The app now starts its Codex app-server from one of its helper processes instead of from its main window process, so Superba took the app's core for an editor's Codex: a switch could not confirm the new core after a hot restart, running turns of the app were not seen as the app's, and the Overview listed the app's core as an editor process. Superba now counts an app-server started by one of the app's own helper processes as the app's. It also reads the app-server's new options for the app's bundled plugins (Codex 0.173), which made it take the core for an unknown Codex command after ChatGPT was reopened, so a switch then waited a minute for a core it never found.
- ChatGPT 26.1123: the minimum Codex version the app accepts is read from the app again (26.1123 writes it in another form); Superba used its built-in 0.141.0, which is also what 26.1123 requires, so nothing changed in practice.
- ChatGPT 26.1123: after a hot switch, the open chat no longer often shows "This is open in another app — Close it there to continue here" in place of the message box. App 26.1123 lets only one Codex core at a time write a chat, and on a restart it starts the new core before the old one has let go of the chat (about 2 s), so its new core could not open the chat again and the app waited for "Retry" (9 of 16 hot switches on Linux). Superba now does what "Retry" does when that notice shows within a minute of a hot switch; the notice may show for a few seconds.
- ChatGPT 26.1123: Superba reads which chat is open again. App 26.1123 keeps the views of chats opened before in the window, hidden, and Superba took the first of them for the open chat: after a full restart it could return to another chat than the one that was open, and a running reply could be attributed to the wrong chat. Superba now takes the chat whose view is shown.

## [0.1.2-alpha.5] - 2026-11-30

### Fixed
- Router mode left on with no local router behind it (support ticket 16234): switching to a key provider such as Krill is no longer blocked with "router mode is on, but the local router is not available (network error for http://127.0.0.1:…/_superba/v1/health)" while the Router page says "Router off — Codex connects to the provider directly" and offers only a greyed-out "Turn on the router…". When the router lost its last member (a provider's plain HTTP no longer confirmed, the last member removed on the Router page while the service was not installed), Superba removed or left behind the router but kept router mode on, so every later switch tried to go through a router that was gone; the sidebar's green dot read that stored setting too. Router mode now goes off together with the router. With router mode on and the router's service not installed and not answering, a switch to a key provider connects directly, says so in the preview, and turns router mode off once it succeeded (a router that is installed but down still blocks, as before: its service manager restarts it). The Router page shows when router mode is on but Codex connects directly (the official login, or no router running) and offers "Turn off the router…", which only turns router mode off when nothing goes through the router; the sidebar's dot shows only while Codex actually goes through the router. Already in that state: within half a minute of starting Superba (the router watchdog, also `spb router watch`), router mode is turned off with a notice "Router mode was on, but the local router is not installed…", without touching Codex; the next switch to Krill connects directly. Turn the router on again on the Router page when you want it. `spb router disable` still works too.
- Cost estimates of hundreds of millions of dollars after "Calibrate from billing…" (support ticket 16234): a two-request "你好" turn through the router showed ≈ $11,784,881.56 in the stats line, and the Overview showed $297 million for a day that cost $2.03. The calibration divided the provider's bill for whole UTC days, including usage from before the router was installed, by the few requests the router had logged since, and calibrating again compounded the stored ratio, which could reach × 350,680,000. Calibration now compares only the days the router logged in full (from the day after it first carried the provider's requests, and only days with no request the price table cannot price), estimates them again from their tokens at list price instead of the costs stored with the old ratio, so calibrating twice gives the same ratio, and suggests nothing below 20 requests or $1 at list price on those days. A ratio outside × 0.000001 to × 100, typed or calibrated, is refused, and the dialog says why. After updating, a ratio saved out of range is ignored (estimates use × 1): the Models page says so next to "Prices & calibration…", where it can be set again. Request-log rows recorded with such a ratio are priced again from their tokens when the updated router starts (Superba restarts it after an update), so the Usage page, the Overview's 今日 and 本月, and `spb router stats` show list-price estimates instead of millions. Costs the range allows are left as recorded, and stats lines already written into past answers stay as they are.
- Windows: Settings → Data directory → "Move all data" no longer fails with "…\gui-instance.lock: The process cannot access the file because another process has locked a portion of the file. (os error 33)" and rolls back (support ticket 16240). The running Superba window keeps that file locked for as long as it runs, and Windows does not let another reader through such a lock, so the move stopped at that file. The move now leaves it at the original data folder with the window's other start-up files, as it already did for `gui-instance.json`. A later start of Superba after a move also looks for the running window there, so it brings that window forward instead of opening a second one.

## [0.1.2-alpha.4] - 2026-11-30

### Changed
- Codex settings catalog up to Codex 0.174.0-alpha.9, with 0.169.1, 0.170.0, 0.171.0, 0.172.0 and the 0.171.0-alpha.13.2 bundled in ChatGPT 26.1120 (catalog serial 34, feeds serial 17). All 1213 settings and feature flags have current Chinese names and explanations, none missing or stale; entries whose stage or default changed upstream (`concurrent_reasoning_summaries`, `mcp_connection_sharing`, `mcp_lazy_stdio_startup`) or that upstream removed (`skill_search`, `code_mode_host_grpc`, `hosted_search_policy`) say so.

### Fixed
- ChatGPT 26.1120 (GitHub issue 36, PR #37 by 90ji): the speed menu (Fast) is back with an API key, and forced message predictions work again. App 26.1120 writes part of its renderer code in a form Superba could not read, so it planned nothing for that build and the log said "cannot split webview/assets/async/163341….js"; its queued-turn check also changed and would not have matched. Superba now reads both forms and the new check; a build planned before is planned again at the next start of ChatGPT from Superba. Checked on app 26.1120.50957 (Linux) and 26.1111.21308; the reporter confirmed the Fast entry on the Windows build 26.1120.6357.

## [0.1.2-alpha.3] - 2026-11-18

### Added
- GPT-6.2 Sol and GPT-6.2 Astra: listed (with their reasoning efforts and Fast tier) for providers that do not list their models, and priced on the Usage page (6.2 Astra $8 / $40 per 1M tokens standard, 6.2 Sol at 6.1 Sol's prices). With Krill they appear in ChatGPT once Krill lists them; switch again (or restart ChatGPT from Superba) to refresh the list.
- Codex session data on another disk (GitHub issue 15): Superba → Data → "Codex session data" and `spb data codex where|move <DIR>|restore` move Codex's conversations (`sessions` and `archived_sessions`, which can grow to many gigabytes on the system drive) to a folder on another local disk. Superba copies and verifies every file, then leaves links with the same names in the Codex home (a directory junction on Windows, no administrator rights needed), so the ChatGPT app, the Codex CLI and editors keep working unchanged. Quit Codex first; the old copy is removed only after the new one is verified, an interrupted move is undone at the next start, and "Move back" returns the data to the Codex home. Doctor warns when the drive holding the data is not connected.
- Several official ChatGPT accounts (GitHub PR #20 by nm6566, issue #21): Providers → Official ChatGPT login lists the saved logins with their subscription and the five-hour and weekly Codex limits left (rounded bars coloured by what is left, reset times; a weekly-only account leaves the five-hour column empty). Add an account through the browser sign-in or save the current login; switch to one from that page or from the Overview's provider menu, through the usual preview, turn checks, restart (ChatGPT restarts to sign in with the other account), verification and rollback. The login Superba saved before is the first account, nothing to migrate. Logins stay encrypted in Superba's vault; limits are read every minute (also while Superba is in the tray) with Codex's own client in a private, disposable Codex home, one account at a time, never during a switch, keeping the last result with its time when a read fails. `spb chatgpt list|add|save|use|remove|quota` does the same from a terminal.
- Router → Failover and recovery → a switch to turn failover off (`spb router failover on|off`; GitHub PR #25 by mikifuns). Off, each request goes to one line (its conversation's, else the first in order, even while it cools down) and an error on it goes back to the tool instead of moving to other lines or providers; the line's failures are still recorded and shown. On (the default) behaves as before.

### Fixed
- The Usage page's request log no longer runs past the right edge when more than 500 requests match: the "Newest 500 shown" note pushed the status, client and source filters and the table out of the window (GitHub PR #25).
- Windows, ChatGPT 26.1111: after a hot switch (also turning the router on or off) and after ChatGPT's first-start Windows setup, the app no longer stays on "Couldn't check Windows setup" and refuses to send ("Unable to send message / Couldn't check Agent sandbox status") until "Try again" is clicked. App 26.1111 asks again whether its Agent sandbox is ready right after every restart of its Codex core, often before it is ready to answer, and then keeps the failure. Superba now repeats that check the way "Try again" does, for a minute after a hot switch and for ten minutes after it opened ChatGPT (the app's first-start setup restarts the core itself); the banner may show for a second or two.

### Known issues
- Codex session data moved to another disk is reached through directory junctions; on Windows, elevated processes started by the OpenSSH server refuse to follow them ("untrusted mount point"), so an elevated Codex run over SSH cannot read moved sessions. Normal and elevated desktop processes are not affected.

## [0.1.2-alpha.2] - 2026-11-16

### Fixed
- Windows, ChatGPT 26.1111 from the Microsoft Store: switching no longer fails with "Windows does not let other programs run the Codex inside the ChatGPT app package … no identical copy under %LOCALAPPDATA%\OpenAI\Codex\bin". On recent Windows 11 builds (above 26200, or 26100/26200 with update revision 9278 or later) app 26.1111 runs its Codex straight from the package and no longer copies it out, so opening ChatGPT never produced the copy Superba looked for. Superba now uses the app's own copy when there is one and otherwise copies the packaged Codex (and its three helper programs) into its data folder itself (`app-codex/`), checks every file's size and SHA-256, and runs that; older copies are removed. About 490 MB per app version. When copying fails, the message says what was tried and what to do.
- A `SUPERBA_APP_PATH` (or app location) pointing at a versioned folder inside `WindowsApps` follows the installed version of that package after a Store update instead of breaking; doctor says the variable is not needed for the Store app and how to remove it.

### Added
- ChatGPT installed outside the default folders is found: Superba reads the uninstall entries in the Windows registry (current user and machine, 64- and 32-bit) and the path of a running ChatGPT. If it still is not found, set it under Settings → General → "ChatGPT app location" (choose the folder or paste the path; it is checked before it is saved and shows the app and bundled Codex versions) or with `spb app path <folder>` (`--clear` to go back to automatic detection). The Store app is detected automatically and needs no location. "No local Codex was found to build the model catalog" now says where to set it.
- The local router compresses its uploads to providers: request bodies Codex sends uncompressed (Codex compresses only with a ChatGPT sign-in) go out with zstd on every line not known to refuse it. A line that answers a compressed body with a decode error gets the body again uncompressed and is left uncompressed for 24 h; an ordinary error does not count against it. Upstream WebSockets offer `permessage-deflate` and use it when the provider agrees. `spb router status` shows the bytes before and after compression. Typical Codex request bodies shrink by half or more.
- Codex settings catalog up to Codex 0.171.0-alpha.5, with 0.168.0, 0.169.0 and the 0.169.0-alpha.11.1 bundled in ChatGPT 26.1111 (Chinese names and explanations for every new setting).

## [0.1.2-alpha.1] - 2026-11-15

### Added
- Message predictions in the ChatGPT desktop app with an API key, direct or through the router: after a reply, the composer suggests your likely next message as ghost text, and Tab turns it into a draft you can edit. Superba → General → "Force message predictions" (on by default; not in safe mode). The app normally asks chatgpt.com for each prediction, which needs a ChatGPT sign-in; Superba answers the composer's request itself through the app's own Codex (`thread/sample`) with the prompt chatgpt.com uses (version 5) and its reasoning effort (high). A ChatGPT sign-in keeps the app's own predictions. Each prediction is one more model request per turn on your key or relay. Works with app builds 26.1103 and 26.1106; other builds are left unpatched.

### Fixed
- Model tests send an `x-opencode-session` header (`superba-test-<uuid>`, one per test), so tests against opencode-backed providers no longer fail: the Models page's test through the router, and the provider test (provider page, setup wizard, `spb site probe --responses`). Normal requests are unchanged.

## [0.1.1] - 2026-11-14

The first stable release since 0.1.0: everything in the 0.1.1 alphas (the entries below give the details), the same code as 0.1.1-alpha.21. Installs on the stable channel update from 0.1.0; installs on the preview channel update from the alphas.

### Breaking
- Krill and custom-site keys are always written as API keys; personal access token (PAT) mode is gone (alpha.16). A saved PAT profile reads as an API-key profile, and the first start after the upgrade rewrites an applied PAT provider as an API key with the same key.

### Highlights
- ChatGPT's own speed menu (Standard / Fast / Ultrafast) works with API keys, and its model controls offer Max.
- "Models in ChatGPT": Codex's own models only, or mixed with the providers' other chat models, flat or per provider through the router, with reasoning efforts, context windows and prices for them.
- The optional local router: failover across lines and providers, a merged model catalog, protocol conversion between OpenAI Responses, Chat Completions, Anthropic Messages and Gemini, request statistics and a Usage page, and a watchdog that switches Codex back to direct when the router stops. A network blip no longer takes every line down.
- Claude Code and other coding tools (dsh, opencode, pi, ZCode, WorkBuddy): connection, models, settings, installation and updates.
- Notifications for finished tasks, approvals and failures through Telegram, Feishu, WeCom, DingTalk, WeChat relays, Bark, ntfy and webhooks.
- One-click import from the Krill website (`superba://import/v1`, alpha.16), from cc-switch and AI Toolbox, and a hand-off to those tools.
- Sessions: a session browser, legacy session migration, and recovery of projects the desktop app dropped.
- Codex settings: the full catalog with Chinese descriptions up to Codex 0.170.0-alpha.2, a "Common" list including sub-agents, background work and compaction, and "New in latest".
- macOS and Windows packages are signed; Superba updates itself.

### Known issues
- A ChatGPT conversation that once fell back from WebSocket to HTTP (for example after a mixed model the router serves over HTTP) stays on HTTP until a new conversation or an app restart: Codex keeps that choice for the session.
- With "Mixed models" on a direct Krill connection, models outside Krill's Codex list go to Krill's Codex endpoint; use the local router if one does not answer there.
- gemini-4-carbon's price changes on 2026-12-01; this release still has the earlier price.

## [0.1.1-alpha.21] - 2026-11-14

### Added
- One setting decides which models ChatGPT and Codex offer, for direct and routed switches alike: Models → "Models in ChatGPT". "Codex models only" (the default) keeps Codex's own models with their reasoning efforts, speed tiers and context windows. "Mixed models · flat" adds the providers' other chat models under their own names (for example `deepseek-v4.1-flash`, shown as "DeepSeek V4.1 Flash"); image, video, audio and embedding models are left out, and a model several providers list appears once. "Mixed models · provider prefixes" adds one entry per provider (`krill/deepseek-v4.1-flash`, "DeepSeek V4.1 Flash · Krill") that stays on that provider; it needs the local router, and a direct connection offers the flat list. The setting is the router's former "Router model list" and keeps its value; the Models page now shows it with or without the router.
- With the router, the model list Codex reads is what the router publishes. Since alpha.16 an API-key Codex never asked the router for its list, so the router's modes, provider prefixes and hidden models did not reach ChatGPT. A provider's model that only its standard list names is offered right away on a native Responses endpoint; its tool test on the Models page is optional (a protocol conversion still needs it).
- Official list prices for deepseek-v4.1-flash (DeepSeek's `deepseek-flash`, with its off-peak prices), kimi-k3.1-pro, gemini-4-hydrogen and gemini-4-carbon (its new prices from 2026-12-01 are not in this table yet). Doubao Seed 2.1 is priced only in CNY by its vendor and is not added; set its price on the Models page.

### Fixed
- Krill's mixed models keep their Codex entries whole: 6.1 Sol and 6 Astra keep Ultrafast and every reasoning effort next to models from Krill's standard list. Before, one such model turned every entry into a reduced one.
- A provider's model without metadata offers every reasoning effort the installed Codex offers (low to ultra) instead of none, and a context window for its family instead of 64K (or a copied 272K on a direct connection): Gemini 1M; Kimi, Qwen, Doubao, Grok 256K; GLM, Claude 200K; DeepSeek and others 272K. Set the exact window per model on the Models page.
- Prices are found whatever the case of the model name (`GLM-5.3` uses `glm-5.3`) and for dated snapshots (`deepseek-v4.1-flash-1017` uses `deepseek-v4.1-flash`).
- The Router page's line order leaves disabled lines out ("国内极速（首选） → 三网优化 CDN", not "… → 海外线路" when that line is off).

## [0.1.1-alpha.20] - 2026-11-14

### Fixed
- Router mode: ChatGPT now lists gpt-6.1-sol and offers Ultrafast with the local router, as on a direct switch. Through the router, Codex signs in with an API key and never asks the router for its list, so ChatGPT showed only the models built into its Codex (no 6.1, only Fast). With ChatGPT's speed menu on, the switch to router mode now writes a model catalog file from the members' lists, with Krill's own entries (and the tiers Krill declares) unchanged. It is a snapshot: a model a member adds later appears after the next switch.
- Krill no longer brings every model of its `/v1/models` list into ChatGPT's picker (grok, gemini, kimi, deepseek, GLM, gpt-image...). With the model source "Auto" or "Standard" they were added as bare entries, and Krill's own models lost part of their entries. A Krill catalog (direct, and each Krill router member) now keeps the models of Krill's Codex list, the models Codex knows and the models with a per-model setting; the model a provider is set to is always kept. Custom sites are unchanged.
- The local router no longer takes every line down when this computer's network blips (Wi-Fi change, proxy reload, waking up) and then answers errors for up to a minute while the lines are fine. One failed health probe only makes a line suspect (it keeps serving and is probed again 1.5 s later; a second failure takes it down), at start-up too. When every line is down at once, a request tries each of them instead of only one, all lines are probed every 2 s and the wait before the next try stays at 5 s instead of doubling to 60 s. A single line that is really down is skipped and retried as before.
- macOS: Cmd+W closes Superba's window (into the menu bar, or as set in "When the window is closed"), like the close button. It did nothing.
- A change made in ChatGPT's own model picker (model, reasoning effort, speed tier) is no longer offered "Let another tool manage it": that is no other tool, and the hand-off put Codex's whole configuration back to what it was before Superba (no Krill models, no Ultrafast). Take over and Keep remain.

### Added
- ChatGPT's model controls offer the Max reasoning effort with an API key. Desktop app 26.1106 shows only the efforts of its "Available reasoning efforts" setting (Settings → General), whose default leaves Max out, and may hide that setting with an API key. When Superba opens ChatGPT with the speed menu on and an API key or personal access token, it adds Max to that setting if it was never set (`enabled-reasoning-efforts` in `.codex-global-state.json`); a choice you made is kept, and a ChatGPT sign-in is left alone.

### Changed
- The Codex settings page's "Common" list adds the sub-agent settings (multi-agent on/off, sub-agents' default model and reasoning effort, how many run at once, nesting depth), the background terminal's longest wait, background pre-compaction and the end-of-turn compaction threshold, the approvals reviewer (automatic review), the goal token budget, developer instructions and the tool output token limit. The deprecated `features.multi_agent` and `personality` leave it (catalog serial 27).

## [0.1.1-alpha.19] - 2026-11-13

### Fixed
- With ChatGPT's speed menu on (the default), a Krill provider with an API key now gets Krill's own model list in ChatGPT, through a model catalog file written at the switch: gpt-6.1-sol and gpt-6.1-terra appear (the list built into ChatGPT's Codex lacks them), and the menu offers Ultrafast where Krill declares it (gpt-6.1-sol, gpt-6-astra). In alpha.18 only Fast showed, and only for the built-in models. The speed tier is no longer put into the model name (`gpt-6-astra-fast`) for the desktop app; it goes as `service_tier`, as chosen in the menu. With the speed menu off, the earlier behaviour (no catalog file unless needed, tier-suffixed model names) is unchanged. Custom sites keep their own "Models in the picker" choice. The next switch to the Krill provider writes the file (`spb switch` or Apply on the Providers page).
- The list now comes from Krill, so ChatGPT shows Krill's models (for example no 6 Luna or 5.5 when Krill does not list them). A model Superba wrote as `<model>-fast` / `<model>-ultrafast` becomes `<model>` again.
- Windows: when ChatGPT has never run since it was installed, the model list cannot be built yet (user bug 143). The switch now goes on without it and says so; switching again after ChatGPT has run once adds it. Other reasons for a model catalog file (per-model settings) still stop the switch as before.

### Changed
- The catalog and setting descriptions are updated to Codex 0.170.0-alpha.2, adding 0.167.2. All 1148 settings and feature flags have current Chinese descriptions, with none missing or stale (new: `daybreak_program_propagation`, `incremental_tools_legacy_gcp`, `multi_environment_mcp` and Guardian's `sync_elastic_sections.<name>.nested_tool_names`; `incremental_tools_legacy` no longer covers Google Cloud).

## [0.1.1-alpha.18] - 2026-11-12

### Added
- ChatGPT's own speed menu (Standard / Fast / Ultrafast) works again with API keys. Since alpha.16 every Krill and custom-site key is written as an API key. With one, the desktop app hides its speed menu, ignores the `service_tier` Superba writes, and sends every turn at Standard (a ChatGPT sign-in or a personal access token got the menu). When Superba opens ChatGPT, it now attaches to the window over the loopback debugging port before the first page runs. It then swaps the four modules that make that check for copies that also accept the local host signed in with an API key. The menu offers the tiers each model's catalog entry lists (Ultrafast where the catalog has it), the chosen tier is sent as `service_tier` (`priority` / `ultrafast`), and the provider decides what it costs. Nothing on disk is changed. The copies are planned once per app build from its `app.asar` (about half a second, cached under `cache/speed-menu/`) and used only when the page registers exactly the planned module source. For an app build whose checks look different, the app runs unchanged and the log says why. Verified on app 26.1106 (Linux). On by default: Superba → Settings → General → "ChatGPT speed menu with API keys". It takes effect the next time Superba opens ChatGPT and is not available in safe mode. A window that was already open, or one opened while Superba was not running, keeps the app's own behaviour. The Models page shows "Set in the app's own speed menu" instead of "The desktop app runs Standard in API-key mode".

## [0.1.1-alpha.17] - 2026-11-12

### Fixed
- Superba no longer writes `features.context_management`, `features.token_budget.enabled` or `features.token_budget.use_history_notes_extension` into Codex's `config.toml` (user bug 144). New Krill profiles had them preset from the old PAT tutorial and every switch wrote them back, so removing or changing them by hand never stuck. Existing profiles drop the three keys; at the next start of the window Superba quietly removes the values it wrote from `config.toml` (once, configuration only, nothing is restarted; `spb`-only users get the same at their next switch). A value you set yourself is kept and no longer reported as "changed outside Superba".
- New Krill profiles no longer preset `features.fast_mode = true` (already Codex's default) or `suppress_unstable_features_warning = true`. Existing profiles keep them. `web_search = "live"` stays.
- Windows: when the ChatGPT/Codex desktop app is installed as an MSIX package, Superba runs the copy of Codex the app extracts to `%LOCALAPPDATA%\OpenAI\Codex\bin\…` (only if its size and SHA-256 match the packaged file) instead of the file inside `WindowsApps`, which some systems refuse to start ("Access is denied", os error 5) (user bug 143, GH#32). This covers the model catalog (Apply now, preflight), the version check, the settings page's feature list and the notification hooks check. Without a matching copy Superba says to open ChatGPT once and try again.
- CI and release builds install Ubuntu packages through public mirrors when the runner's own mirrors don't resolve.

## [0.1.1-alpha.16] - 2026-11-12

### Added
- One-click import from the Krill website (feature 140): a `superba://import/v1?key=<API key>[&name=<name>]` link always targets the built-in Krill provider (it updates the existing Krill provider's key, or adds one), always asks first in a confirmation dialog with the masked key, goes to a running window when there is one, and never logs the key. The `superba:` scheme is registered on Linux at window start, by the MSI on Windows and in `Info.plist` on macOS. See `docs/deeplink.md`.

### Changed
- **Breaking:** Krill and custom-site keys are always written as API keys (`auth_mode = "apikey"`, no `chatgpt_base_url`, no `CODEX_AUTHAPI_BASE_URL`); personal access token (PAT) mode is gone (user bug 139). Desktop app 26.1106 never confirms an account for a PAT, so a queued follow-up message failed with "Account is not confirmed". This covers direct switches, the local router (now plain HTTP on loopback, no certificate), WSL distributions and remote hosts. The Automatic / PAT / API key selector is removed, a saved PAT profile reads as an API-key profile, and an auth address or router certificate bundle written by earlier versions is cleared at the next switch.
- One-off PAT→API-key migration: at the first start of Superba's window after the upgrade, an applied provider whose `auth.json` still holds the token Superba wrote is written again with the same key as an API key (configuration only; a running ChatGPT picks it up at its next restart or launch through Superba). `spb` runs the same migration before its first command that may write (not `--dry-run`); a lock lets only one of them do it. A line that refuses the key, or a plan that needs an answer, asks for one manual switch instead.
- The first API-key launch of the desktop app keeps its sidebar, composer and model choices in a Codex home a PAT or app 26.1103 used.
- The catalog and setting descriptions are updated to Codex 0.169.0-alpha.10, adding 0.167.0, 0.167.1 and 0.167.0-alpha.4.1 bundled with desktop app 26.1106. All 1144 settings and feature flags have current Chinese descriptions, with none missing or stale.

### Removed
- **Breaking:** the `spb` `--auth` flag (`switch`, `remote apply`, `key check`, `profile add`/`edit`), the PAT column of `spb lines` and the auth-line field of `spb status`.

### Fixed
- Archiving a chat in the desktop app works now that Superba signs in with an API key (user bug 134).
- Update progress bars (Superba's own update, and installing or updating the Codex app and other tools) are repainted every frame and ease towards each report instead of jumping about 12 times a second (user bug 138); "Reduce motion" shows reports as they are.

### Known issues
- In API-key mode desktop app 26.1106 does not send speed tiers: Fast/Ultrafast set in Superba apply to terminal Codex only, and the app's model picker shows no speed icons (an app-side gate; terminal Codex is unaffected).
- One-click import is tested end to end on Linux only; the Windows MSI registration and macOS link delivery are not run-tested.

## [0.1.1-alpha.15] - 2026-11-10

### Added
- Custom API-key providers may use a plain-HTTP Base URL on a trusted network (user bug 133, GH#24). Superba asks for an explicit confirmation that the key and conversations cross the network unencrypted, shows a persistent "plain http" badge, sends nothing to an unconfirmed plain-HTTP line, never sends plain HTTP through a proxy, and takes a site out of the running router before saving a withdrawn confirmation. PAT and built-in sites stay HTTPS-only.

### Fixed
- Looking for dropped projects stops waiting for a busy Codex database after 0.5 s of real time on macOS too, and an unreadable `config.toml` is logged instead of ignored.

## [0.1.1-alpha.14] - 2026-11-10

### Added
- Projects the ChatGPT desktop app dropped can be brought back (user bugs 135, 136): Superba lists the folders still in the app-server's project list (and, unticked, folders only seen in chats), you tick the ones to restore, and they are written back the next time Superba starts the app, after a backup.
- A per-provider "Turn off OpenAI telemetry" switch (user bug 137), off by default.

### Fixed
- Desktop app 26.1103 no longer loses every project and shows the onboarding page on each PAT launch (user bugs 135, 136): before Superba starts the app it folds the per-account project state back (backup in `backups/app-state/`) and sets the onboarding-completed flag when it is missing (user bug 129), in the CODEX_HOME the launched app actually reads.
- The desktop app's Chinese UI no longer needs a proxy on every launch (user bug 137): Superba stopped writing `analytics.enabled = false` for PAT, which kept the app from caching its remote language switch. Old Krill profiles drop the old preset once, and the active provider is re-applied once (config only, no restart).
- macOS self-update finishes when the window is hidden, minimised or covered, a bundle replaced but not yet restarted is reported as installed, and an old failure no longer sticks on the Updates page or its badge after a manual install (user bug 130, GH#28).
- Direct providers can hide models from the row's eye button or right-click menu, and models hidden upstream are labelled separately (user bug 131, GH#27).
- A model the provider adds later is marked pending and offered through "Apply now", with a banner when Codex's catalog is out of date (user bug 132, GH#26).
- A router-prefixed model name left in config.toml is restored to its plain name when the line lists no models (GH#16).

### Known issues
- Archiving a chat in the desktop app fails under PAT sign-in (user bug 134): an app-side limitation. Switching Krill's auth to API Key works around it.

## [0.1.1-alpha.13] - 2026-11-06

### Added
- Every tool shows its own icon: Codex, Gemini CLI, ZCode and pi join dsh and opencode with official MIT/Apache-2.0 assets, WorkBuddy uses the installed app's icon, and Claude Code shows Anthropic's Claude mark only to identify the tool. Sources and licenses are recorded in the third-party notices.
- The catalog and setting descriptions are updated to Codex 0.168.0-alpha.4, while retaining 0.166.0-alpha.6 bundled with desktop app 26.1029. All 1132 settings and feature flags have current Chinese descriptions, with none missing or stale.

### Fixed
- Usage no longer undercounts turns carried over the router's WebSocket (user bug 123). Each `response.create` frame takes its own `client_metadata` instead of inheriting the handshake's warm-up metadata, so turns are included in usage statistics; server-side billing was never affected.
- The Superba window uses less memory in four places (user bug 125): CJK fallback fonts are memory-mapped once per file and shared across weights; Windows uses smaller Direct3D 12 allocation blocks, 65,536 view descriptors and one queued frame; Linux/glibc uses at most two malloc arenas; and Overview process snapshots skip each process's threads.

## [0.1.1-alpha.12] - 2026-10-27

### Added
- Model catalog and feeds up to Codex 0.166.0-alpha.1 and desktop app 26.1021, with GPT-6.1 Terra (500K context, 872K max) and its OpenAI list prices (standard, priority and flex, ≤272K and >272K); Chinese text for every new or changed setting.

### Fixed
- The local router serves Codex over WebSocket again (user bug 122). Every install routes by model through the merged catalog, and since then every WebSocket handshake was answered with 426, so Codex logged "Falling back from WebSockets to HTTPS transport" and used HTTP every turn. The router now accepts the handshake and lets each `response.create` frame's model choose the member, as an HTTP request's does (provider namespaces, aliases, upstream and per-provider model names, failover across WebSocket lines). A later turn whose model another provider serves reconnects there. A model WebSocket cannot carry (a standard-endpoint or protocol-converted provider, one without WebSocket, router compaction capsules) closes the socket for Codex to reconnect, and that reconnect gets the 426 that moves the session to HTTP. The request log records these turns as WebSocket requests on the line that served them.
- The scheduled Codex catalog update no longer fails on a desktop build known only from the Windows Store or on the unsigned feed index it regenerates, and opens its pull request as the krill-release GitHub App.

## [0.1.1-alpha.11] - 2026-10-26

### Fixed
- Configs, auth addresses (`CODEX_AUTHAPI_BASE_URL`), restore points and WSL distributions still on the old Krill endpoints (`https://api-slb.krill-code.net`, `https://api.krill-code.net`, `https://api.cdn-krill-ai.com`) are recognised as their own line again (国内极速, 海外线路, 三网优化 CDN) instead of an unknown line or the overseas fallback. alpha.10 matched only the new endpoints, so a restore looked like a full restart, the Overview lost the auth line, and importing an old 国内极速 or CDN URL picked 海外线路. Superba still writes the new endpoints, at the next switch.

## [0.1.1-alpha.10] - 2026-10-26

### Changed
- Krill lines use new endpoints: 三网优化 CDN `https://api.kbsfdxc.com`, 海外线路 `https://api.kbsfdxc.net`, 国内极速 `https://api-slb.kbsfdxc.net`. Profiles pick them up at the next switch.
- Models page: the actions column never clips, upstream names are readable (同名 when equal), compact window/compaction inputs.

### Fixed
- Router failover cooldowns set by keyboard or UI Automation are saved and survive a restart.
- WSL: a slow login shell no longer fails a switch, Update now or `spb wsl update` (cached environment, then plain login, then plain environment, with a warning); every WSL step gets a minimum time.
- A relaunched ChatGPT whose window never appears is reported with what to do, not "skipped".
- Overview request-path captions are readable by screen readers; the Remote hosts pending note wraps beside Update now.

## [0.1.1-alpha.9] - 2026-10-23

Changes since [v0.1.1-alpha.8](https://github.com/krill-lab/superba/releases/tag/v0.1.1-alpha.8).

> **alpha.7 users: the in-app update to this version fails on Windows (msiexec
> 1619, fixed in alpha.9's updater) — download and run the MSI manually once.**

### Added

- An Overview for every coding tool: today's use per tool, each tool's route
  to its provider, and Claude Code's own requests (read from its transcripts)
  next to Codex's in the request log.
- A session browser on the Sessions page: search, links to each session's
  folder and transcript, and exports. Session migration moved to Tools.
- Turn a provider's line off without deleting it, from the Providers page or
  the command line; neither the router nor a direct switch uses a disabled line.
- Mixed login: keep the official ChatGPT account for remote features while the
  models go through the router, and add the official ChatGPT plan as a router
  member. Providers has a switch for it on the official login.
- Failover rules on the Router page: the cooldowns, which HTTP statuses fail
  over, how long a conversation stays on its line and whether it returns to
  the preferred one. Overview and Providers describe the rules you set.
- A Routing tab on Usage shows where each request went, every hop it tried and
  any protocol conversion.
- Codex settings has a "New in latest" category with the keys the newest Codex
  releases add.
- Superba finds tools that are not on PATH, lets you pick a program's path, and
  uses Homebrew by default on macOS. Installed tools get their own sidebar
  entries, and tools show their icons on Usage, the Overview and the Router.
- Prices moved to the Models page, with long-context price bands, 5-minute and
  1-hour cache writes, time-window prices and other vendors' list prices.
- `superba --command` runs a page command at start-up.

### Changed

- The Router page is one flat page: the service sits under the status line and
  the Claude Code section is gone. Its price section is now a link to Models.
- The Cmd/Ctrl+K command palette and the Overview's ⋯ menu are gone. Superba
  settings has an inline filter instead, and the "跳到" label before its section
  list is gone.
- Every search box has a clear button and clears with Esc.
- Write confirmations show every change in full.

### Fixed

- A tested provider model reaches Codex, and switching the Models display mode
  takes effect at once.
- Windows: paths handed to other programs or shown to you are never in the
  `\\?\` form; processes Superba cannot open no longer block quitting the
  app, and the ones it cannot end are named; screen readers can open Router's
  sections and see which settings section is current.
- WSL: the distribution's model is named when the profile sets one.
- macOS: only the ChatGPT/Codex apps count as a desktop install.

### Limits of this preview

- Windows and macOS packages remain unsigned, as before. macOS packages are
  not notarized.
- The built-in catalog snapshot must be re-signed by a maintainer to carry the
  new price feed.

## [0.1.1-alpha.8] - 2026-10-20

Changes since [v0.1.1-alpha.7](https://github.com/krill-lab/superba/releases/tag/v0.1.1-alpha.7).

### Fixed

- Apply WSL routing configuration before restarting the desktop app, so its
  remote connection uses the selected router instead of returning to login.
- Quote notification hook commands correctly on Windows when executable,
  configuration or hook paths contain spaces.
- Dialogs never grow taller than the window: the title and the buttons stay in
  view and the content between them scrolls. Turning the router off no longer
  produces a confirmation whose buttons are off screen.
- Plan notices are grouped and sorted: repeated notices of one kind become one
  line with a count and an expander ("32 models are not in the built-in
  catalog of this Codex version"), blocking notices and warnings come first,
  and informational notes are collapsed.
- Turning the router off keeps the model picked through a router provider
  prefix (`provider/gpt-6.1-sol` becomes `gpt-6.1-sol`) instead of falling
  back to the first model the line lists, and says so as a warning.

### Limits of this preview

- Windows and macOS packages remain unsigned, as in alpha.7. macOS packages
  are not notarized.
- Fast mode availability depends on the model and upstream provider.

## [0.1.1-alpha.7] - 2026-10-20

Changes since [v0.1.1-alpha.6](https://github.com/krill-lab/superba/releases/tag/v0.1.1-alpha.6).

### Added

- **Claude Code** connection, model, settings and diagnostics pages, with direct
  connections or a local router. Configuration changes have a preview, backups
  and restore, shared with the other coding tools.
- **Tools** configuration for dsh, opencode, pi, ZCode and WorkBuddy / WorkBuddy AI,
  plus Gemini CLI configuration through the Gemini router ingress. Applied
  tool configurations keep their chosen provider until explicitly reapplied.
  `spb claude`, `spb harness` and `spb tools` expose the corresponding operations.
- **Tool installation and updates** in Superba → Updates: Claude Code, dsh,
  opencode, pi, ZCode and WorkBuddy / WorkBuddy AI, with versions, progress,
  cancellation and operation logs. New opencode installs use OpenCode 2;
  existing installs retain their major version. Available actions depend on
  the platform and the tool's installer and updater.
- **Notifications** for task completion, approval requests and failures through
  Codex and Claude Code hooks, plus Superba switch, router and update events.
  Configure them in Superba → Settings → Notifications or `spb notify`.
  Channels include Telegram, Feishu / Lark, WeCom, DingTalk, ServerChan,
  PushPlus, Bark, ntfy and signed webhooks, with quiet hours, rate limits,
  deduplication and opt-in reply summaries. ([#12](https://github.com/krill-lab/superba/issues/12))
- **Protocol conversion** between Anthropic Messages, OpenAI Responses,
  Chat Completions and Gemini, including a `/gemini` ingress. Native endpoints
  take precedence; conversions can be disabled by direction. The tools and
  router show whether a connection needs conversion. The `/openai/v1` ingress
  also supports native Responses and Chat Completions forwarding.
- **Merged router model catalogs**, combining built-in models, provider Codex
  catalogs, standard model lists and user overrides, with source errors and
  capability checks shown on the Models page. Optional `<provider>/<model>`
  names pin a provider while bare names retain failover order; legacy `krill/`,
  `krill-usage/` and `krill-balance/` prefixes are accepted in router mode.
  ([#16](https://github.com/krill-lab/superba/issues/16))
- **PAT per-model settings**: custom context windows and auto-compaction limits
  now use a model catalog in key-based PAT profiles too. The official ChatGPT
  profile keeps Codex's own catalog. ([#14](https://github.com/krill-lab/superba/issues/14))
- **Router-managed compaction** for eligible models synthesized from standard
  model lists, using authenticated encrypted summaries. Each selected target
  keeps its own native or synthetic compaction behavior during failover.
- **Data location and storage controls** in Superba → Data, including usage,
  request-record retention, cache cleanup and relocation of Superba's data with
  progress, verification and rollback. CLI: `spb data where|move|usage`.
  ([#15](https://github.com/krill-lab/superba/issues/15))
- **Launch at login** for the current user, with an option to start in the tray.
  If a usable tray is unavailable, the window opens so the app stays reachable.
- **Usage by tool**, request and session filters, router ingress cards and
  per-tool statistics-line settings.

### Changed

- Consolidated maintenance in the bottom **Superba** entry: Overview, Updates,
  Settings, Diagnostics and Data tabs. Settings uses one scrolling page with
  section links; all installs and updates live in Updates. The main Overview
  menu is named **Actions**.
- Refreshed the window frame and sidebar, removed duplicate headings, and let
  the unified update list use the available width.
- Routed PAT connections retain model speed-tier metadata for the desktop
  app's Fast-mode lightning control where the upstream supports it. Catalog
  caching preserves those fields and handles conditional requests.

### Fixed

- Restore Original defaults to restoring the original routing and moving
  session provider IDs back; keeping `openai_base_url` is an explicit choice.
- Preferred-line changes reload the router configuration. Routing status uses
  the recorded endpoint and mode, including local PAT, instead of guessing
  from the authentication method or URL text.
- WSL cold starts have bounded waits and clearer progress and failure stages;
  failed update results remain available.
- macOS launch-at-login, reopening a hidden window and dismissing setup;
  CJK font alignment and background conversion of cached system fonts.
- Session-lock diagnostics recover holder information from per-file-descriptor
  locks where the system-wide lock list does not expose it.
- Sessions refresh after migration and rollback without requiring a manual rescan.
- Uninstall restores the authentication endpoint owned by Superba when switching
  from routed PAT to a direct API-key profile.
- Narrow windows keep Claude settings readable and avoid overlapping network
  source controls and provider/router settings.

### Limits of this preview

- Moving the data location moves **Superba data only**. It does not relocate
  Codex's own home, raw conversations or session database, or change where
  future Codex conversations are stored. Codex disk usage is shown separately.
- Phone replies that continue a task are **design-only** in alpha.7. Personal
  WeChat notifications use ServerChan or PushPlus; no native personal-WeChat
  bot or two-way approval/reply control is included.
- Protocol conversion does not make every model in the merged Codex catalog
  usable. Newly synthesized standard-list models need a successful tool probe;
  entries marked **Needs protocol conversion** remain unavailable through that
  catalog path. Probe results are held in memory and may need to be repeated
  after a router restart.
- Merged-catalog and encrypted-summary routing use HTTP fallback. Native
  provider-encrypted history cannot be decoded for a synthetic model; return
  to the original provider or explicitly start a new conversation.
- PAT per-model settings do not provide concurrent official ChatGPT and API
  authentication. Speed tiers still depend on upstream capabilities; there
  is no blanket Fast or Ultrafast support for every provider or model.
- ZCode and WorkBuddy installers are managed on Windows; macOS and Linux use
  download links. WorkBuddy retains its own updater. Gemini CLI configuration
  is included, but Gemini CLI installation and updates are not managed here.
  Tool installation inside WSL and Windows ARM64 packages remain out of scope.
- macOS validation for this candidate relies on hosted CI tests and DMG/Finder
  checks. The full Mac device matrix was not rerun because the test VM is
  unavailable; earlier device checks do not establish full coverage of this build.

## [0.1.1-alpha.6] - 2026-10-19

[Release](https://github.com/krill-lab/superba/releases/tag/v0.1.1-alpha.6).
The cumulative overview below is retained from the alpha.6 source and covers
0.1.0 through alpha.6, rather than changes introduced by alpha.6 alone. Its
navigation, limitations and validation notes describe that historical snapshot;
the alpha.7 entry above supersedes them where applicable.

First public version: a desktop launcher (`superba`, egui), a headless CLI (`spb`)
and an opt-in local router (`superba-router`) that point OpenAI Codex — the
ChatGPT / Codex desktop app, the `codex` CLI and the SSH hosts the app is
connected to — at the Krill relay, at any OpenAI-compatible Responses API site, or
back to the official ChatGPT login.

### Switching and connections

- **Hot switching** of the line and the auth mode while the desktop app keeps
  running: Superba rewrites the keys it owns in `config.toml` / `auth.json` and
  asks the app (over its loopback DevTools port) to restart its Codex core. The
  window, the open conversation and the recents list stay; the next turn goes to
  the new line with its full history (about 1 s on Linux).
- **Restart planning**: hot restart, full app restart (cross-auth-family
  changes, an unusable launch-time auth address, session migrations, an app not
  started by Superba) or no restart, computed before anything is written and
  shown with a cancellable countdown (Esc / Ctrl-C).
- **Providers**: a provider is a site, its lines in priority order (the next
  line is used when the first is unusable), the auth choice, the key, the model
  and the Codex settings Superba manages for it. Adding, renaming, duplicating
  or editing a provider that is not in use only saves it; switching is a separate
  action, and a restart is offered only when the applied provider changes. The
  Providers page has a list with a context menu, inline rename, Test and Delete
  (confirmed), and an add-provider dialog and first-run wizard that share the same
  option cards.
- **Import from cc-switch and AI Toolbox**: Providers > Add > Import from other
  tools, the first-run wizard, the command palette and `spb import ccs|ai-toolbox
  [--dry-run] [--json] [--select NAMES] [--on-conflict skip|rename|update]` read
  the Codex providers of cc-switch (`cc-switch.db` schemas 1 to 20, `config.json`
  v1 and v2) and AI Toolbox (`ai-toolbox.db` schemas 4 to 29) without writing to
  them (databases with pending changes are read from a private copy). A Krill line
  becomes the Krill preset on that line, any other address a custom site with its
  lines, model and model mapping; keys go into Superba's key storage. A preview
  per tool shows each target, whether the key comes along (a key in the keychain
  or an environment variable stays behind, with a note), and conflicts with
  existing providers (skip by default, rename or update). Non-Codex providers,
  ChatGPT logins and proxy-only providers are listed with the reason; unknown
  versions are skipped with one. Nothing is written to Codex and nothing restarts.
- **Automatic authentication** for Krill keys: a personal access token (PAT,
  `CODEX_AUTHAPI_BASE_URL` persisted in shell rc blocks, `environment.d`,
  LaunchAgent or `HKCU\Environment`) where the line supports it, else a plain
  API key, always with the reason: a line whose edge blocks the PAT endpoints,
  a plain-http line, a custom base URL, router mode, or an installed Codex (the
  app's bundled one or the CLI first on the PATH) too old for PAT. PAT or API key
  can be pinned under Advanced; a pinned mode never falls back.
- **OpenAI-compatible sites** from the GUI or `spb site`: add by base URL,
  model mapping, probe (latency, key, model list, one Responses request), attach
  a key later.
- **Running turns**: switches wait for running turns (`--wait-turn`) or
  interrupt them on request (`--force`); after a restart Superba returns the app
  to the conversation that was open.
- **Verification and rollback**: new core process, owned config keys, auth
  (whoami against the auth address the app uses), authenticated line check and
  "not on the login page"; a failed verification rolls back (automatically in
  the GUI after a 10 s countdown). Every switch is journaled; interrupted
  switches are finished or rolled back on the next start.
- **Restore**: the original configuration (the state before Superba's latest
  takeover, byte for byte when nothing else changed), the official ChatGPT login
  (stashed encrypted, ChaCha20-Poly1305), or any earlier generation; `spb
  uninstall` also removes Superba's rc blocks, launcher entries and the router
  service.
- **Coexistence with cc-switch, AI Toolbox and Codex itself** (GH#5): Superba
  owns exactly what its last switch wrote (its `config.toml` keys, the
  `auth.json` credential, its `CODEX_AUTHAPI_BASE_URL` values). A later change by
  another program is detected at start-up, before every write and while the
  window is open, attributed (cc-switch or AI Toolbox with their provider, from
  their own stores and the markers they write; Codex's own sign-in; the Codex
  app's model picker; a hand edit) and shown key by key with the credential's
  shape. Nothing is overwritten without an answer: take over again (GUI, `spb
  switch --take-over`, or the question `spb` asks at a terminal), let the other
  tool manage Codex (`spb hand-off`: Superba restores only the keys it still
  owns, keeps the other tool's changes and an encrypted copy of both files, and
  owns nothing until the next switch takes over from a fresh baseline), or leave
  it for now. Restore, uninstall and the router's fallback keep every external
  change and say so (`--take-over` restores those too); quitting writes nothing.
- **Session provider migration** for users of the old Krill tutorial
  (`model_provider = "krill"`): sessions in `state_5.sqlite` and rollout files are
  migrated to `openai` (and back) with backups, a ledger and exact rollback.
  While it runs, Superba holds Codex's own writer coordination lock, so a Codex
  that starts meanwhile waits instead of writing a session being migrated; only
  a few files are open at once whatever the session count (hundreds of sessions
  used to fail under macOS's limit of 256 open files with a wrong "a Codex
  process holds …" message). Errors keep the real OS cause ("too many open
  files" with the limit, permission denied, file not found), and the binaries
  raise their soft open-file limit at startup (up to 8192, within the hard
  limit).
- **Remote hosts** connected to the app over SSH are switched together with the
  local machine (system `ssh`, `BatchMode`, secrets only through stdin), with
  their own settings plan; their sessions and Codex versions are listed per host.
  The ChatGPT remote-control devices and WSL distributions the app also reports
  are listed read-only under the app's name for them (`spb remote list` shows each
  host's kind) and are never probed, synced, switched or scanned over SSH.

### Models and speed

- **Models page and `spb models`**: the provider's model list (fetched and
  cached, with Superba's signed list as fallback), the default model and
  reasoning effort, a context window and auto-compact limit for all models or
  per model (shown as default or custom, validated, reset to default), display
  name, hidden models and the upstream name. The same numbers appear in the GUI,
  the CLI and the generated `model_catalog_json`, which is written only when an
  override, "show site models" or a tier through the model name needs it.
- **Speed tiers** Standard / Fast / Ultrafast (`spb speed`, Overview, Models):
  what each tier does for the terminal and for the desktop app is shown per
  provider (the desktop app in API-key mode runs Standard; a tier given through a
  `-fast` / `-ultrafast` model name only where the site supports it).
- **The model stays across a change of authentication**: for a provider without
  a default model, turning the router on (or switching between PAT and API key)
  writes the model Codex runs with now, because with an API key Codex and the
  desktop app choose a default of their own (often `gpt-5.5`). The plan shows it
  ("Keeps the model in use") and says how to choose another; turning the router
  off drops it again when the PAT's own default is the same model. WSL
  distributions that follow this computer get the same rule for their own
  Codex (their own `config.toml`, line and Codex version), named per
  distribution in the plan, and with the app's "Run Codex in WSL" the plan says
  the app's Codex inside that distribution keeps the model too.
- **Signed feeds** (`spb feeds`): model, price and version lists signed with an
  Ed25519 key, fetched through configurable mirrors with the built-in lists as
  fallback; GitHub proxies are off unless enabled under Preferences → Network,
  and every download is checksum-verified.

### Codex versions and the desktop app

- **Updates page, `spb codex` and `spb app`**: the Codex versions the app, the
  CLI and each remote host run, with their fit to each other; install a Codex
  release into Superba's store (downloads verified), update or roll back the
  standalone CLI, **pin** the desktop app to a Codex version (full restart,
  `CODEX_CLI_PATH`), and check the newest ChatGPT desktop app build for this
  system. Downloads are verified and the install command is shown, never run with
  elevated rights.
- **Windows: the ChatGPT app installer package.** The Updates page (下载安装包)
  and `spb app download [--source official|store] [--open]` download the app's
  MSIX for this machine from OpenAI's server (`windows-release.json` on
  persistent.oaistatic.com) or, as the fallback or by choice (Preferences >
  Network), from the Microsoft Store CDN with links resolved by
  store.rg-adguard.net, a third-party resolver. Downloads show progress, can be
  cancelled and resume (`Range` + `If-Range`); each file is checked (size, the
  listed SHA-1 and the CDN's own, the manifest identity `OpenAI.Codex` of
  OpenAI's Store publisher, and the signature with `WinVerifyTrust`), framework
  packages it still needs are fetched too, and the package is opened with App
  Installer, where you click Install: never installed silently, never elevated.
  Afterwards the page offers to reopen ChatGPT through Superba so hot switching
  keeps working.

### Superba updates

- **Check**, on the update channel: **Stable** reads `releases/latest` of
  `krill-lab/superba` (final releases only), **Preview** one page of `releases`
  and takes the newest release including alpha, beta and release candidates by
  semantic-version precedence (`alpha < beta < rc < final`, drafts skipped). Until
  the user chooses (Preferences → Updates, the Updates page, `spb self-update
  check|install --channel stable|preview`), a pre-release build uses Preview and a
  final build Stable, so a preview user is offered the next alpha (user bug 73).
  One request per check, ETag cached per channel, 8 s deadline, at start-up, every
  24 hours and on demand (Updates page, Cmd/Ctrl+K "Check for Superba updates",
  `spb self-update check [--json]`). GitHub's limit of 60 requests an hour
  without an account is respected: a rate-limited answer stores the reset time,
  nothing is asked before it (also not on demand) and the last answer stays shown.
  Only a release newer than the running build is offered, never an older one: a
  preview build on Stable waits for the next final release; an older version is
  installed only when named (`spb self-update install --version 0.1.0`, refused on
  Windows, whose installer only upgrades). A release page that answers 404 / 401
  is shown as a calm "can't check right now" state, not an error. Preferences:
  "Check for Superba updates automatically" (on) and "Update channel".
- **UI.** A "Superba" section at the top of the Updates page (installed and latest
  version, the channel with "You're on preview 0.1.1-alpha.3 · latest preview … ·
  latest stable …", release notes as plain text, Update now / Later / Skip this
  version, last checked), an Overview to-do item and a dot on the sidebar's
  Updates entry.
- **Install** (after a click, or `spb self-update install` with confirmation /
  `--yes`): the package for this OS and architecture is downloaded from the
  release's download path (GitHub, a mirror of exactly that path, or an opted-in
  third-party proxy), verified for size and SHA-256 against the same release's
  `SHA256SUMS.txt`, extracted with the Codex-package path and link rules, smoke
  tested (`spb --version`) and swapped in place: macOS replaces `Superba.app`
  (the old bundle stays as a backup until the new one has started), Linux replaces
  the binaries; on Windows the verified MSI is run (`msiexec /i ... /passive`) by
  a copy of `superba.exe --finish-update` after Superba has exited. A folder that is not writable ends in the verified package plus short
  manual steps. A running local router service is restarted onto the new binary.
- **Log.** Each attempt is logged step by step in `logs/selfupdate.log` (the
  last attempts are kept): download and checksum, the swap, and on Windows the
  wait for Superba to exit, the `msiexec` command line and exit code with its
  meaning (plus a verbose installer log), the router restart and the relaunch.
  A failed update is shown at the next start with the reason and the log path,
  stays on the Updates page and in `spb self-update check`.
- Tests-only overrides `SUPERBA_SELF_UPDATE_API` and `SUPERBA_SELF_UPDATE_DOWNLOADS`
  accept only https or loopback http.

### Codex settings

- **Codex settings catalog** (`catalog/`): which `config.toml` keys and
  `[features]` each Codex release understands, generated from the release's own
  `config.schema.json`, feature registry and legacy aliases, with official
  English descriptions; Chinese descriptions are written by people (missing ones
  are shown as such). Built in and signed; fetching updates is implemented but
  off by default; a scheduled workflow proposes updates for new Codex releases.
- **Settings page and `spb settings`**: search, categories, stage and version
  badges, availability per target (app, CLI, each remote host), current value vs
  default, reset, curated migrations of legacy keys, and a cross-check with
  `codex features list`. Settings are filtered per Codex home by the versions
  that read it, and every switch previews each changed key (from, to, target,
  reason). Krill providers start with Krill's recommended settings.
  `spb settings list|get` without `--profile` show this computer's `config.toml`
  like the settings page, also on a fresh install or with the official login
  (user bug 72); edits without `--profile` go to the key-based provider applied
  on this computer, and with none applied the command says where a setting can
  be stored instead. `--profile` shows or edits one provider's own settings; the
  built-in `official` and `original` explain that they have none.
- **Edit Codex files** (GitHub issue 9): Settings → Edit Codex files, the
  command palette and `spb config edit|check|backups|restore` edit Codex's own
  `config.toml` and `auth.json` of this computer, a remote host or a WSL
  distribution. TOML / JSON highlighting with line numbers; a check as you type
  (syntax errors with line and column are never saved, values of the wrong type
  for the Codex versions reading the file need "Save anyway", unknown,
  deprecated and renamed keys are warnings); Format keeps every comment;
  `auth.json` keys are masked until shown (never in logs, diffs or `--json`);
  the diff and the managed keys an edit changes are shown before saving; every
  replaced version is backed up encrypted (newest 50 per file) and listed with
  the switch pre-images and the original, each restorable with a diff. A save
  is the user's own change (GH#5: never reverted by itself, the next switch
  asks, a restore keeps it, named as the editor's on the Overview), and Codex in
  effect (GH#4) names the running Codex still on the old file. `spb config edit`
  uses `$VISUAL` / `$EDITOR` (notepad on Windows) on a private copy, checks it
  when the editor closes and asks before saving.

### Router, usage and account

- **Remote compaction per provider** (GitHub issue 3): Codex compacts with a
  `compaction_trigger` request to the provider and only that provider can read
  the result, and for the configuration Superba writes it has no local-compaction
  setting. The Connection tab and `spb profile compaction <id> [--check]` show
  whether a provider compacts natively (Superba's check: one tiny compaction
  request, a few tokens, cached a week; Krill is native) with an override
  (`--compaction auto|native|unsupported`); the switch preview warns about a
  destination that cannot compact and counts recent conversations another site's
  provider compacted; the local router sends compaction requests only to members
  that can compact and keeps every compacted conversation with the member that
  made it (HTTP and WebSocket, no failover elsewhere, a clear error instead).
- **Conversations started on another provider** (GitHub issue 11): continuing
  one on a provider that cannot read the content another provider encrypted in
  it (hidden reasoning, a sub-agent's task, encrypted tool results) stopped
  every turn with `invalid_encrypted_content`. The local router now leaves out
  exactly what the provider refuses (a sub-agent task that is plain text stays
  as text) and sends the request once more, and leaves the same items out of
  the conversation's later turns before they go (HTTP and WebSocket; an event on
  the Router page and a line in the request detail). In direct mode the switch
  preview counts the recent conversations that would stop and the Overview /
  `spb status` names conversations that did, with what to do.
- **Usage history from cc-switch and AI Toolbox** (GitHub issue 1): the import
  dialog and `spb import usage ccs|ai-toolbox [--dry-run] [--remove]` preview
  (requests, daily totals, date range, recorded cost) and import their Codex
  usage records into the Usage page, read-only and once per request (the tool's
  ids), costs as recorded, rows from Codex's session files skipped where Superba
  reads them itself; imported rows show their source and the source filter
  (`spb usage --source`) selects them.

- **Local router (opt-in, off by default)**: `superba-router`, a per-user
  service on `127.0.0.1` (systemd user unit with an XDG autostart fallback,
  LaunchAgent, `HKCU` Run entry), forwards this computer's Codex requests to
  member providers (Krill lines and custom sites, each with its own key) with
  per-request failover (connection failures, resets before any answer,
  502/503/504, edge interceptions; never on 401/403/429), conversation
  stickiness, SSE / WebSocket / zstd passthrough and model mapping. Turning it on
  and off goes through the normal switch flow; a watchdog (GUI, `spb router
  watch`) switches Codex back to a direct line when the router stays down for
  20 s. The official ChatGPT login is never routed; remote hosts stay direct.
  `spb router status | install | enable | disable | uninstall | watch` and the
  Router page.
- **A stable router port**: the router listens on a per-user port in
  17000–19999, below every OS ephemeral range (Windows and macOS 49152–65535,
  Linux's configured `ip_local_port_range`), chosen once and kept across
  restarts, so another program's outgoing connections no longer take it after a
  reboot. When another program does hold it while the router is down, the
  watchdog (after its 20 s grace) and Install / Restart move the router to the
  next free port and point Codex — and WSL distributions behind NAT — at it
  through a normal router-on switch instead of leaving router mode; the WSL
  firewall rule names no port, so the move needs no new approval.
- **Router capacity and "too many open files"**: the router serves a bounded
  number of requests and WebSocket sessions at once (a quarter of its soft
  open-file limit, at most 512) and of inbound connections, keeps a capped
  upstream connection pool, and starts with a soft limit of 8192 open files
  (LaunchAgent `SoftResourceLimits`, systemd `LimitNOFILE`, and its own raise at
  startup). A request over the limit, or one that meets "too many open files"
  on this computer, gets a 503 `local_router_busy` that Codex retries; it is
  never a failover and never marks a line down (under macOS's 256 limit about
  110 concurrent requests used to make every line look down). `spb router
  status`, `spb router doctor` and the Router page show the capacity and recent
  shortages.
- **Request log and usage statistics** (Router and Usage pages, `spb usage`):
  recent requests with session names, provider, model, tokens, cache and cost,
  filters (provider, model, errors, failover, client), statistics by model,
  provider, day or session, and per-request timing (first token, TPS, the line
  that answered, the transport). It also works without the router: Superba reads
  the usage Codex writes into its session files (read-only, numbers only). The
  router's log is local SQLite with 90-day retention; request and response
  content is not stored unless capture is turned on, and keys are always redacted.
- **Stats line (opt-in, off by default)**: a one-line summary of the turn
  (first token, TPS, tokens in and out) added under replies in the desktop app
  (the interactive CLI on request, never `codex exec`).
- **Account and usage** from standard endpoints only, all optional: balance,
  plan and expiry from `/v1/dashboard/billing/*` on any key-based site; for
  Krill the account e-mail (whoami), daily cost (`/v1/organization/costs`, else
  the summed `cost_usd` of the usage API) and per-model usage
  (`/v1/organization/usage/completions`), fetched on demand and cached on disk
  for 10 minutes (Krill allows 10 usage requests an hour; a 429 keeps the saved
  report). `spb account [--usage]`, the Overview and the Usage page.

### Interface

- **GUI**: Vercel Geist look in light and dark (tabular figures), English and
  Simplified Chinese, a request-path Overview (this computer, router, provider,
  model and speed) with today's cost and an hourly heat strip, Providers,
  Models, Router, Usage, Settings, Sessions, Remote hosts, Updates, Diagnostics
  and Preferences pages, a floating switch overlay with the countdown and the
  settings diff, a Cmd/Ctrl+K command palette, a first-run wizard, keyboard
  navigation, works down to 960 x 640. Choosing another remote host, WSL
  distribution, file or provider shows the choice at once with a spinner and a
  loading state instead of the previous choice's data until the new data
  arrives; only the last choice counts, and a failure or a timeout is shown in
  place with Retry (user bug 83). Every glyph comes from the bundled fonts
  or a CJK font. No demo mode: screenshots come from the real binaries against an
  isolated home and a local mock relay.
- **CLI** (`spb`, also `superba <command>`): `status`, `lines --probe`,
  `profile`, `key`, `site`, `models`, `speed`, `settings`, `account`, `usage`,
  `router`, `switch`, `restore`, `launch`, `sessions`, `remote`, `codex`, `app`,
  `feeds`, `doctor`, `recover`, `uninstall`; `--json` output; `--dry-run` plans
  with the settings diff.
- **Doctor**: stale Codex processes, processes without the PAT auth address,
  foreign environment variables, unparseable configs, keyring problems.
- **Quiet in the background**: installs, Codex binaries and their versions are
  watched by one background monitor (a metadata check of a few paths, focus
  changes, refresh buttons, after switches and installs) instead of being
  detected on every 5-second overview read; no timer starts a process (`codex
  --version`, `lsof`, `systemctl`, `launchctl`, `tasklist`, PowerShell); while the
  window is hidden or minimised only the router watchdog keeps running (it also
  keeps running now, falling back to direct mode when the router dies).
- **Release pipeline**: Linux (glibc x86_64 / aarch64; static musl `spb` +
  `superba-router`), macOS universal (signed and notarized when the signing
  environment is configured; the router inside `Superba.app`), Windows x86_64;
  `superba-router` ships next to `superba` and `spb` everywhere; third-party
  license notices in every archive.
- **Tray icon and "close to tray"** (GH#10): a notification-area icon on
  Windows, a menu-bar item (template image) on macOS and a StatusNotifierItem
  on Linux (no GTK: KDE Plasma, GNOME with the AppIndicator extension, Xfce,
  ...). Its menu opens Superba, shows the provider and line in use with a
  submenu to switch provider, line or back to the official login, opens or
  reopens ChatGPT through Superba, shows the router (on, off, not answering)
  and turns it off or opens the Router page, and quits Superba (the router
  keeps running as its own service). Preferences > Window: "When the window is
  closed: Quit / Keep running in the tray" (Windows and Linux ask on the first
  close; macOS keeps running in the menu bar and leaves the Dock while hidden)
  and "Start hidden in the tray" (off; `superba --start-in-tray`). One Superba
  per user: starting it again shows the running window. A Linux desktop without
  a tray host shows the setting disabled with the reason and quits on close; a
  Wayland window hides by reopening through XWayland.
- **App icon**: a coral krill on a pearl tile for the window, the taskbar and
  every package; on macOS it follows Apple's icon grid (an 824 px
  continuous-corner tile on the 1024 px canvas), so Superba is as big as the
  other apps in the Dock, Finder and Launchpad.
- **macOS disk image**: opening the `.dmg` shows a drag-to-install window:
  Superba on the left, an Applications link on the right, an arrow and the hint
  "拖到 Applications 即可安装 · Drag to Applications to install" on a light
  background in the icon's colours (sharp on Retina), no toolbar or sidebar, the
  app icon as the volume icon. `spb` and the release documents are still in the
  image, hidden in Finder; the ZIP is unchanged.
- **Windows without extras**: the programs link the C runtime statically (no
  VC++ redistributable; the release checks their imports), and the GUI draws with
  Direct3D 12, on WARP, the software rasterizer, where there is no 3D driver (VMs,
  remote desktops; Linux and macOS keep OpenGL). A window that cannot open or a
  crash is explained in a message box and in `logs/superba-gui.log` /
  `logs/superba-crash.log` in the data directory, never a silent exit. Paths are
  shown without the `\\?\` prefix, and the ChatGPT version as release version
  with the package version labeled (`26.1013.40934 (package 26.1013.4894.0)`).

### Security

- The debugging port is loopback-only with `--remote-allow-origins` pinned to
  its origin; its owner is checked before the first request and a mismatch
  disables hot switching for that session. Safe mode launches without it.
- Running as root never opens a debugging port; `sudo` is refused, and so is
  another Windows account than the signed-in user (SYSTEM, `runas`, a scheduled
  task). Running as administrator (an elevated token of the signed-in user, or
  any process with UAC off) is allowed, with a one-time note.
- Keys live in the OS keyring (0600 file fallback on headless Linux), are sent
  only to their site's https origins, never on command lines, never logged,
  and are masked in process listings (`sk-…`, `nb_…`).
- The local router listens on loopback only, requires a random router token,
  swaps in each member's own key (a key never reaches another site), keeps its
  keys in a 0600 file, stores no bodies and logs no keys, tokens, bodies, query
  strings or session ids. See SECURITY.md.
- Release signing runs in a separate, protected GitHub environment; third-party
  actions are pinned to commit SHAs.

### Known limitations

- Hot switching, launch and quit are verified end to end on Linux only (desktop
  app 26.1007 / 26.1013, Codex 0.162). The macOS (LaunchServices launch,
  DevToolsActivePort, `lsof` owner check, `NSRunningApplication` quit) and
  Windows (MSIX activation, `GetExtendedTcpTable` owner check) paths compile and
  are unit-tested but have not run on real machines; Superba falls back to a
  full restart when it cannot confirm the restart bridge.
- The local router has been exercised with the real `codex` CLI and a test
  relay, and its switch-service integration with fakes; router mode with the
  real desktop app (enable, watchdog fallback, hot restarts), the real launchd /
  systemd / Run-key backends and WebSocket passthrough to a relay that accepts
  WebSockets are not verified yet. Leaving out content another provider
  encrypted is verified end to end over HTTP with the real `codex` CLI and the
  Krill test relay; over WebSocket only with a fake upstream (the test relay
  does not accept WebSockets for API keys). Router mode uses API keys only (no
  PAT router mode).
- Restarting the app's Codex core on an SSH remote host through the desktop app
  (`hostId` + `killCodexProcess`) is untested; remote file writes and
  verification are covered by a Docker sshd integration test.
- A turn that is running when the core restarts loses its answer (the user
  message is kept); the app then shows its home screen until the thread is
  reopened, which Superba does automatically when it can.
- The new Codex core inherits the app's launch environment, so PAT keeps using
  the auth address the app was started with until the next full restart.
- On the China Express line the CDN currently intercepts
  `/backend-api/wham/*`, so PAT is unavailable there and Superba uses API-key
  mode on that line.
- Most Codex feature flags have no official English description upstream yet;
  they are shown with an empty description and flagged.
- The desktop app may rewrite its own keys in `config.toml` at any time; if it
  ever changes a key Superba owns right after a restart, verification fails and
  the switch is rolled back (re-applying and resending the restart is not
  implemented yet).
- `uninstall --delete-backups` keeps stored profile keys (remove them with `spb
  profile remove` / `spb key`).
