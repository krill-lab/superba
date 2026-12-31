# Superba architecture

Superba is a cross-platform (macOS, Linux, Windows) Rust launcher that configures
OpenAI Codex — the desktop app (ChatGPT/Codex Electron app), the Codex CLI and the
SSH remote hosts the app is connected to — for the Krill relay
(<https://www.krill-code.com>), for any OpenAI-compatible Responses API site, or back
to the official ChatGPT login. Its core features are hot switching of line and auth
mode through the desktop app's app-server restart, restore of the original
configuration, unified profiles (connection plus the Codex settings Superba manages,
checked against a per-version settings catalog; keys are API keys), and
session provider migration.

Three binaries ship from this workspace, always side by side (section 12):

| Binary | Crate | Notes |
|---|---|---|
| `superba` | `superba-gui` | egui/eframe GUI; `superba <subcommand>` behaves like `spb` |
| `spb` | `superba-cli` | headless CLI; never links GUI libraries (servers, remote hosts) |
| `superba-router` | `superba-router` | opt-in local router, run as a per-user service (section 8) |

Three more crates are libraries / tools: `superba-catalog` (the Codex settings
catalog, section 10), `superba-catalog-gen` (maintainer tool that generates it,
never linked into the binaries) and `superba-msi-ca` (`superba_msi_ca.dll`, the
Windows installer's folder check, embedded in the MSI and never installed;
`scripts/release/README.md`).

## 1. Crate map and ownership

```
                       superba-core  (types + traits only)
        ┌──────────┬────────┼─────────┬────────────┬─────────────┬───────────────┬──────────────┐
 superba-config superba-net superba-sessions superba-appctl superba-remote superba-catalog superba-router
        └──────────┴────────┴─────────┴────────────┴─────────────┴───────────────┴──────────────┘
                              superba-switch  (wires everything)
                          ┌─────────┴──────────┐
                     superba-cli ◄──────── superba-gui
```

| Crate | Implements (from `superba_core::traits`) | Placeholder type | Owner |
|---|---|---|---|
| `superba-core` | defines all contracts, catalog, i18n, facts | — | scaffold |
| `superba-config` | `ConfigEngine`, `EnvPersister`, `SecretStore`, `ProfileStore` | `TomlConfigEngine`, `ShellEnvPersister`, `KeyringSecretStore`, `JsonProfileStore` | config agent |
| `superba-net` | `LineProber` | `HttpLineProber` | net agent |
| `superba-sessions` | `SessionMigrator` | `CodexSessionMigrator` | sessions agent |
| `superba-appctl` | `AppController` | `DesktopAppController` | appctl agent |
| `superba-remote` | `RemoteHosts` | `SshRemoteHosts` | remote agent |
| `superba-catalog` | `CatalogSource` (`SnapshotSource`) | `CatalogStore` | catalog agent |
| `superba-router` | the `superba-router` binary; `RouterManager`, watchdog, admin client | `RouterServer` | router agent |
| `superba-notify` | — (notifications, GH#12: channel payloads and signatures, policy, hook payload parsing, Codex `config.toml` hook edits, rollout enrichment and the failed-turn watcher; depends on `superba-core` only and is used by `superba-switch`'s `notify_*` methods) | `Notifier`, `channels::build`, `policy::decide`, `hooks::parse` | notify agent |
| `superba-import` | — (read-only scan of cc-switch / AI Toolbox stores, mapping, conflicts; used by `superba-switch`'s `import_scan` / `import_apply`) | `read_source`, `preview`, `plan` | import agent |
| `superba-tools` | — (coding-agent tools: per-tool, per-OS descriptors, verified per-user installs, updates, removals; used by `superba-switch`'s `tools` / `tool_run` / `tool_settings`) | `ToolManager`, `ToolHost` | tools agent (t1) |
| `superba-switch` | `SwitchService` (+ `detect_context`, `SwitcherDeps`, `RouterControl`, `settings_catalog`) | `Switcher` | switch agent |
| `superba-cli` | `spb` binary + `superba_cli::main_with_args` | — | cli agent |
| `superba-gui` | `superba` binary | `SuperbaApp` | gui agent |

Dependency rules:

- The five component crates depend on `superba-core` only. They never depend on
  each other. When one needs another's behaviour it receives the trait object:
  `SshRemoteHosts::new(Arc<dyn ConfigEngine>, ..)` renders remote files with the
  same `ConfigEngine::render` the local engine uses.
- `superba-switch` is the only crate that names the concrete implementations
  (`SwitcherDeps::with_defaults`). Tests construct `SwitcherDeps` with fakes.
- `superba-cli` and `superba-gui` talk to `Arc<dyn SwitchService>` only; they take
  types from `superba-core` and the constructor from `superba-switch`.
- Each crate owner edits only their crate directory. Shared files
  (`Cargo.toml` workspace deps, `superba-core`) change through the scaffold owner /
  integration; every plausible dependency is pre-declared in
  `[workspace.dependencies]` and in each crate's `Cargo.toml` so `Cargo.lock` rarely
  changes.

## 2. Contracts

All traits are object safe (`#[async_trait]`, `Send + Sync`) and used as
`Arc<dyn Trait>`. Unwritten functionality returns `Error::NotImplemented`, never
panics.

| Trait | Purpose | Key methods |
|---|---|---|
| `ConfigEngine` | Owned keys of `config.toml` + `auth.json`, journal, baseline, login stash | pure: `render`, `inspect_files`, `capture_baseline` (shared with remote); `read_state`, `baseline`, `snapshot_baseline`, `plan`, `apply`, `rollback`, `recover`, `generations`, `active_credentials`, `login_stash` / `stash_login` / `load_login_stash` (by `StashScope`: local home or remote target), `owned_keys` |
| `EnvPersister` | Persist `CODEX_AUTHAPI_BASE_URL` for future processes | `inspect`, `plan(var, EnvOp)`, `apply`, `revert`, `set_authapi_base_url`, `clear_authapi_base_url` |
| `SecretStore` | Profile keys in the OS keyring (0600 file fallback) | `get`, `put`, `delete`, `backend` |
| `ProfileStore` | `profiles.json` (`ProfileSet`: profiles, custom sites, settings) | `load`, `save` |
| `LineProber` | Latency/health of lines, key validation, auth API health, models, Responses probe, WebSocket / zstd transport probe, remote compaction check, account and usage data | `probe`, `probe_all`, `check_key`, `check_authapi(site, origin, key)`, `list_models`, `probe_responses`, `probe_transports`, `probe_compaction`, `account_summary`, `usage_report` |
| `SessionMigrator` | Session provider scan, migration with backup + ledger, rollback, crash recovery | `scan`, `plan`, `migrate`, `rollback`, `history`, `recover` |
| `AppController` | Installs, CLI binaries, launch with CDP, bridge, hot restart, quit, processes, turn activity, renderer state, daemon, launcher entry | `detect_installs`, `codex_binaries`, `running_session`, `launch`, `probe_bridge`, `hot_restart`, `quit`, `full_restart`, `processes`, `session_and_processes`, `turn_activity`, `renderer_state`, `current_thread`, `return_to_thread`, `restart_daemon`, `stop_daemon`, `remote_connections`, `launcher_entry`, `set_launcher_entry`, `environment_stamp`, `forget_cached_probes`, `stop_process` |
| `RemoteHosts` | SSH hosts: discovery, probe, remote apply/rollback, turn activity, verification | `discover(home, from_app, live)`, `probe`, `plan_apply`, `apply`, `rollback`, `turn_activity`, `verify(RemoteVerifyRequest)`, `read_codex_file`, `write_codex_file` |
| `SwitchService` | Application service for GUI and CLI | `overview`, `sites`, `profile_set`, `save_profile`, `delete_profile`, `save_settings`, `save_site`, `delete_site`, `probe_lines`, `probe_site`, `line_transports`, `provider_compaction`, `import_scan`, `import_apply`, `import_usage`, `check_key`, `account`, `sessions`, `doctor`, `runtime`, `stop_processes`, `open_app`, `recover`, `plan`, `plan_settings`, `execute`, `settings_view`, `edit_settings`, `router_status`, `router_install`, `router_set_enabled`, `router_uninstall`, `router_watch`, `router_fall_back`, `environment_event`, `environment_generation`, `codex_file`, `save_codex_file`, `codex_file_backups`, `codex_file_backup` |
| `SwitchDecider` | Mid-execution questions (wait for turns, force quit, IPC failed, verification failed, close / stop Codex processes) | `decide(DecisionRequest) -> Decision` |
| `SwitchEvents` | Progress events to the UI | `emit(SwitchEvent)` |
| `Clock` | Injectable time (countdowns, ages) | `now`, `monotonic` |

Key types (all in `superba-core`): `Site`/`SiteKind`/`Line`/`Origin`/`CodexPath`,
`AuthMode`/`AuthFamily`/`AuthShape`, `Profile`/`KeyRef`/`Secret`, `Target`/
`RemoteHost`/`SshEndpoint`, `CodexHome`/`DataDir`/`LocalContext`, `LineCaps`/
`KeyCheck`/`KeyAccess`, `ResolvedProfile`/`ResolvedMode`/`ResolvedEndpoints`,
`ApplyPlan`/`ApplyReport`/`Baseline`/`ConfigState`, `EnvPlan`/`EnvApplied`,
`MigrationPlan`/`MigrationReceipt`, `AppSession`/`ProcessInfo`/`TurnActivity`,
`RemotePlan`/`RemoteState`, `RestartKind`/`FullRestartReason`/`BlockReason`,
`SwitchRequest`/`SwitchPlan`/`SwitchOutcome`/`SwitchPhase`/`SwitchEvent`,
`Overview`, `LocalizedText`/`Notice`, `Error`.

Conventions:

- **Plan, then apply.** Every planning method is free of side effects. Writes take
  the plan they execute and re-check file hashes before replacing anything.
  Executable plans (`ApplyPlan`, `RemotePlan`, `SwitchPlan`, `FileChange`) are
  serialize-only: their contents and keys are skipped, so they are never
  deserialized and executed; pass back the value `plan` returned.
- **Failure atomicity.** A writing method that fails restores what it changed
  before returning; if that fails too it says what is left and keeps its journal
  entry for start-up recovery.
- **Transaction and lock.** `superba-switch` holds `DataDir::state_lock` for a whole
  `execute` / `recover` and writes a switch journal (`journal/switch/`) with every
  component receipt (`ApplyReport`, `EnvApplied`, `MigrationReceipt`,
  `RemoteApplyReport`); on start-up it runs `ConfigEngine::recover`,
  `SessionMigrator::recover`, then completes or rolls back its own entries.
  Components never take `state.lock` themselves.
- **Secrets.** Keys travel as `Secret` / `SecretBytes` (zeroize on drop, redacted
  `Debug`, no `Serialize`); `CodexFiles` holds both files as `SecretBytes`
  (`config.toml` may contain MCP tokens). Persisted data holds a `KeyRef`. Plans that
  carry a key (`ApplyPlan::desired`, `RemotePlan::desired`) skip it when serialized.
  Foreign command lines are shown only through `app::redact_argv`.
- **Key scoping.** `LineProber` sends a site's key only to that site's origins
  (`check_authapi` refuses others) and never follows redirects on authenticated
  requests. Plain http is used only on loopback, or for a user-created
  OpenAI-compatible (API key only) site whose `allow_plain_http` consent the user
  gave explicitly (user bug 133 / GH#24), and then only to that site's own saved
  origins. Without that consent a non-loopback http line gets no request at all,
  keyed or not (probes included), and router members of such a site are refused.
  Consented plain-http requests bypass the system proxy (§9).
- **Observations vs. decisions.** Component results are observations;
  `superba-switch` derives decisions (e.g. it sets `ProcessInfo::stale` from start
  times and the generation history, applies the version table, groups shared
  remote homes).
- **Text.** Domain code returns `LocalizedText` (key + English fallback + args);
  binaries render it with `i18n::Catalog` (core catalog in
  `crates/superba-core/locales`, UI catalogs in each binary crate). Error variants
  map to `error.<code>`.
- **Extensibility.** `AuthMode`, `SiteKind`, `Target`, `BlockReason`, ... are
  `#[non_exhaustive]`; behaviour of auth modes is queried through methods
  (`family`, `uses_key`, `needs_authapi_env`, `writes_chatgpt_base_url`), not by
  matching. A future "Krill account display" mode
  (API key wrapped in an unsigned ChatGPT-style JWT, app shell pointed at a
  localhost forwarder) is added as a new variant plus its rendering in
  `superba-config`; `Origin` already accepts `http://127.0.0.1:<port>`.
- **Facts are constants.** Provider id, config keys, auth.json fields, env names,
  IPC message, renderer URL filter, edge-block header and the hot-restart JS live in
  `superba_core::codex`; the marker-block format in `superba_core::env`; Krill lines
  in `superba_core::catalog`.

### Unified profiles and the settings engine

A `Profile` is a connection (site, `line_id` plus ordered `backup_lines`, auth
choice, key) plus `codex_settings`: the `config.toml` keys Superba manages for it
(`CodexSettings`, dotted path -> value, or `null` = remove the key so Codex uses
its default). `profiles.json` schema 2; schema 1 files are migrated on load (v1 PAT
-> `AuthChoice::Auto`, API key stays manual, v1 recommended keys of Krill PAT
profiles become ordinary settings) and the first save keeps `profiles.v1.json`.

- **Auth.** Key-based profiles authenticate with an API key by default,
  directly and through the router. A Krill profile may use its key as a
  personal access token instead (`AuthMode::Pat`, serialized
  `"personal_access_token"`; again from 0.1.2-alpha.7: desktop app 26.1106 never
  confirmed an account for one, user bug 139, and 26.1123 does). PAT applies to
  this computer only: WSL distributions (also "Run Codex in WSL") and remote
  hosts get the key as an API key (`remote_resolution`, a plan info line).
  Through the router Codex holds the router token as its PAT
  (`ResolvedEndpoints::for_pat_router`): model traffic stays on HTTP loopback,
  `chatgpt_base_url` is `https://127.0.0.1:<port>/<backend token>/backend-api/`
  on the same listener, and `CODEX_CA_CERTIFICATE` names a bundle of the
  router's certificate and the user's own roots (cleared, and the user's value
  restored, by any other switch). `key_auth_for(site, caps, wanted)` (`superba-core`) says whether the
  site and the probed line take the key in that mode (`AuthReason::
  LineUnavailable` / `NoKeyMode` / `NoPat`: only Krill-kind sites take a
  token); `key_auth` is the API-key case. Before a PAT switch the planner checks
  whoami with the token (`LineProber::check_key(.., Pat, ..)` turns an unhealthy
  whoami into a rejected key). A former `"pat"` (alpha.15 and earlier)
  deserializes as `AuthMode::ApiKey`, so no old profile turns into a token by
  itself; `AuthShape::Pat` reads as `AuthMode::Pat`. The one-off alpha.16
  migration (`superba-switch::pat_migration`, remove with
  `Settings::pat_migration`) leaves a token alone when the applied generation
  or the profile asks for one.
- Hosted apps (Sound) through the router (`superba-router::hosted_apps`): Codex
  sends `<chatgpt_base_url>/ps/mcp` no credential outside chatgpt.com, so the
  backend token in the address (an HMAC of the router token) shows whose request
  it is. With it the MCP server, `ps/apps/batch` and the plugin entries go to
  the first Krill member with its key, never to another member or a custom site.
  `tools/call` is sent once (another line only when it was not delivered); a
  relay without Sound leaves the local empty answers. `server/discover` must be
  answered -32601, or Codex never sends `initialize`.
  The same token opens dictation (`/transcribe`, any line, may be asked again),
  the file records of hosted tools (`/files` with a `codex_connector_id`; other
  uploads stay local) and the relay's video MCP server (`/v1/mcp/video`).
- Voice (`superba-router::realtime`): a WebSocket upgrade on `/realtime` below a
  router prefix, or on the bare Codex base URL (where Codex opens it), is joined
  to the first Krill member's `/v1/realtime`, bytes unread. It needs the router
  token, never uses the domestic fast line and fails over only before the upgrade.
- PAT restarts (`rules::decide_local`): API key <-> PAT is a full restart
  (`FullRestartReason::AuthModeChanged`: the app signs in to the token's account,
  confirms it and replaces its window); a PAT destination whose auth address the
  running app was not started with (`AppSession::authapi_env`) is a full restart
  too (`AuthAddressChanged`; `CODEX_AUTHAPI_BASE_URL` is read once by the app's
  main process and inherited by every app-server). PAT -> PAT on the same line
  stays hot. Every launch through Superba (`Switcher::prepare_auth_launch_env`,
  switches and `spb launch`) sets `CODEX_AUTHAPI_BASE_URL` to the origin of the
  home's `chatgpt_base_url` when `auth.json` holds a token, and removes it
  otherwise. A PAT launch registers no page patches (the token's account has
  the app's own speed menu and predictions, and 26.1123 replaces the first
  window after the account is confirmed).
- Config shapes:- **Superba's own settings** (`superba_core::settings::OwnSetting`) sit on the
  settings page and in `spb settings` like Codex settings but have no
  `config.toml` key: their paths start with `superba.` (`CodexSettings` refuses
  them), and their values are fields of the profile. The first are persistent
  mode's time limit, `Profile::persistent_limit` (`PersistentLimit`):
  `superba.persistent_turn_budget.hours` (1..=720, unset = the model's own
  budget) and `superba.persistent_turn_budget.renew` (default on). See the
  model catalog's persistent-mode time budget below.
- **Persistent mode's time budget.** Reasoning effort `persistent` reads
  `model_messages.persistent_turn_budget` of the model's catalog entry
  (`instructions`, `deadline_template`, `budget_seconds`,
  `refresh_interval_seconds`; Codex 0.177.0-alpha.4 and later, compared with
  the pre-release: the app's 0.177.0-alpha.2.1 does not read it). It is a soft
  limit: Codex tells the model the deadline (and once
  `refresh_interval_seconds` have passed, the next request moves it to that
  moment plus the whole budget); it never stops the turn. Upstream only
  gpt-6.3-astra has one (24 h, renewed after 12 h, from rust-v0.177.2). The
  feed's `ModelSpec::persistent_turn_budget` carries it (with its `source`),
  and `superba_models::build_catalog` (last step, `apply_persistent`) gives an
  entry without one its model's budget: the consumer's own entry for the
  model when it bundles one (none if that entry has none), else the feed's
  (so a generic entry on a Codex that does not bundle the model gets it;
  generic entries never keep the template model's), then applies the
  profile's limit to every entry with a
  budget, tier-suffix copies included: `budget_seconds = hours × 3600`, the
  `N-hour` in the instructions rewritten, `refresh_interval_seconds` half the
  budget or removed. Older consumers get neither. A limit that changes a
  budget asks for a catalog file on its own (`CatalogReason::PersistentBudget`,
  optional like the speed menu's: a failure is a warning) only when the
  catalog's consumer (the desktop app's Codex, or the terminal Codex when no
  desktop app is detected) reads the field and some entry has a budget; that
  file lists what Codex lists without one: its bundled models with an API key,
  the site's list with a personal access token, the router's catalog with
  mixed login. The router's `/models` adds no budget itself: routed entries
  reach Codex through that file.
- Config shapes:

| Mode | config.toml (owned keys) | auth.json | env |
|---|---|---|---|
| Krill API key | `model_provider="openai"`, `openai_base_url` (`/backend-api/codex` or `/codex/v1` per `LineCaps`), `chatgpt_base_url` restored, the profile's Codex settings | `{"auth_mode":"apikey","OPENAI_API_KEY":K}` | none; a `CODEX_AUTHAPI_BASE_URL` Superba persisted for a PAT is cleared |
| Krill PAT | `model_provider="openai"`, `openai_base_url=<line>/backend-api/codex`, `chatgpt_base_url=<line>/backend-api/` (https only), the profile's Codex settings | `{"personal_access_token":K,"OPENAI_API_KEY":K}` | `CODEX_AUTHAPI_BASE_URL=<line origin>`: in the app's launch environment, and persisted for terminals (`EnvOp::Set`) |
| Krill PAT through the router | `model_provider="openai"`, `openai_base_url=http://127.0.0.1:<port>/backend-api/codex`, `chatgpt_base_url=https://127.0.0.1:<port>/<backend token>/backend-api/` | the PAT form with the router token | `CODEX_AUTHAPI_BASE_URL=https://127.0.0.1:<port>` and `CODEX_CA_CERTIFICATE=<router>/codex-ca.pem`, both like a PAT's auth address |
| Compatible site | `model_provider="openai"`, `openai_base_url=<base>`, the profile's Codex settings | API key form | none |
| Official | owned keys removed | stashed ChatGPT login restored | may stay |

- Never write custom provider ids or `[model_providers.openai]`. Sessions are listed
  only when their provider equals the current one (`state_5.sqlite`
  `threads.model_provider`, rollout `session_meta.model_provider`); legacy Krill
  users have `model_provider="krill"` and are migrated to `openai`.
- `thread_history_*.sqlite` stores byte offsets into the uncompressed rollout
  files (`thread_turns.rollout_byte_offset` / `rollout_end_byte_offset`,
  `thread_history_projection_state.next_rollout_byte_offset`). Any rewrite of a
  rollout line must shift them; `superba-sessions` does.
- At start-up the app runs the user's interactive login shell once and merges its
  environment over its own. With zsh an `rc` export of `CODEX_AUTHAPI_BASE_URL`
  (`~/.zshenv`) wins over the value Superba injects at launch; with
  `SHELL=/bin/bash` the injected value won over `~/.bashrc` / `~/.profile` exports
  (e2e, app 26.1007). The env persister writes its marker block before launching,
  so both carry the same value unless the user's own rc line comes after the
  block. A hot restart does not re-read either.
- The desktop app writes its own keys to `config.toml` at any time (`[desktop]`
  settings, bundled `[mcp_servers.node_repl]` / `[mcp_servers.cua_repl]`), also
  right after a hot restart; verification therefore compares Superba's owned keys,
  not the file hash. The app lists threads of every source except `exec` (so a
  migrated `codex exec` session stays out of the recents list).
- Remote compaction (Codex 0.155+; GitHub issue 3): Codex sends the history with a
  `{"type":"compaction_trigger"}` input item to the ordinary `…/responses`
  endpoint (HTTP or WebSocket), expects exactly one `compaction` output item
  (`encrypted_content`, readable only by the provider that made it) and sends it
  as input in every later request of the conversation; `…/responses/compact` is
  no longer called. The built-in `openai` provider always compacts remotely
  (0.149–0.161: default-on `features.remote_compaction_v2`; 0.162+: the
  provider's capability). `capabilities.remote_compaction = "unsupported"`
  exists only on `[model_providers.<custom id>]`, and built-in ids cannot be
  redefined, so for the configuration Superba writes there is no local
  compaction switch: Superba warns and routes instead (section 8).
- Codex trusts extra roots from `CODEX_CA_CERTIFICATE` or `SSL_CERT_FILE`.
- On Linux, Chromium overwrites `/proc/<main pid>/environ` (the app's environment
  is read from its app-server child) and rewrites the command lines of its
  `--type=` children into one space-separated word.
- OS process start times are whole seconds and, on Linux, derived from the boot
  time, which drifts from the wall clock (~0.7 s measured); comparisons with
  Superba's own stamps use `rules::PROCESS_START_SLACK_MS` (5 s).

## 4. Data flow of one switch

```
UI selects a profile / line (auth: the profile's choice, Automatic by default)
 └─ SwitchService::plan(SwitchRequest)                       [superba-switch]
     ├─ ConfigEngine::recover / read_state / baseline        pending journal, provider, drift
     ├─ ProfileStore::load + SecretStore::get                resolve profile and key
     ├─ LineProber::probe / check_key                        LineCaps, key access per line
     ├─ AppController::detect_installs / codex_binaries      version gates (table in switch)
     ├─ LineProber::list_models                              model catalog check
     ├─ SessionMigrator::scan                                legacy provider? reverse migration?
     ├─ AppController::running_session / probe_bridge        CDP + bridge + app's authapi env
     ├─ LineProber::check_authapi                            whoami health on the app's origin (rule 7)
     ├─ AppController::turn_activity, RemoteHosts::turn_activity
     ├─ ConfigEngine::plan, EnvPersister::plan, SessionMigrator::plan, RemoteHosts::plan_apply
     └─ SwitchPlan { primary: RestartKind (+ reason), restarts, diffs, choices, alternatives, warnings }
 └─ UI: hot -> countdown bar (Armed, default 5 s, Esc = zero writes)
        full restart / migration -> explicit confirmation (ConfirmFull)
        blocked -> reasons; choices -> re-plan with answers
 └─ SwitchService::execute(plan, options, decider, events)
     ├─ TurnCheck / WaitingTurn                              turn_activity; SwitchDecider on busy threads
     ├─ (full) Quitting                                      AppController::quit; ForceQuitConfirm via decider
     ├─ (migration) CloseConsumers                           stop daemon; user closes TUI/IDE, or asks Superba
     │                                                       to stop them (StopProcesses: graceful where the OS
     │                                                       allows, then ForceStop only on a second answer)
     ├─ Applying (state.lock + switch journal)               snapshot_baseline (first time) -> ConfigEngine::apply
     │                                                       (auth.json then config.toml) -> EnvPersister::apply
     │                                                       -> SessionMigrator::migrate; any failure -> rollback
     ├─ Restarting                                           re-check turns 200 ms before IPC;
     │                                                       AppController::hot_restart(local)
     │   or Launching                                        AppController::launch (CDP + CODEX_AUTHAPI_BASE_URL)
     ├─ remote hosts in parallel                             RemoteHosts::apply -> hot_restart(hostId, kill) -> verify
     ├─ Verifying                                            new app-server after T0, hashes, whoami/models, renderer
     ├─ NavRestore / Recovery / RollingBack                  return_to_thread; retry IPC once; rollback + restart
     └─ SwitchOutcome (+ stale CLI processes, runtime view, remote results, notices)
```

The restart decision (first match wins) is documented on
`superba_core::RestartKind`: blocked → session migration → cross auth family → app
not running → no CDP / no bridge → hot. CLI processes get `NextLaunch`, the daemon `DaemonRestart`, remotes
`AppServerHot { host_id, kill_remote: true }`.

The state machine is split: `Idle`, `Planning`, `Blocked`, `Armed`,
`ConfirmFull` live in the UI (no writes happen there); `execute` reports the rest
as `SwitchEvent::Phase`. Mid-execution questions go through `SwitchDecider`; the GUI
shows a dialog, `spb` answers from flags (`--wait-turn`, `--force`,
`--allow-full-restart`) or `DecisionRequest::safe_default`.

Remote discovery merges three sources: `RemoteHosts::discover(home, from_app,
live)` reads `.codex-global-state.json` itself and receives the hosts the renderer
knows (`AppController::remote_connections`, with `hostId`) and the live ssh links
(`AppController::processes`), so `superba-remote` never needs a CDP client.

## 5. Storage

Codex home (`CODEX_HOME` or `<home>/.codex`, `superba_core::CodexHome`):
`config.toml`, `auth.json`, `state_5.sqlite` (under `CODEX_SQLITE_HOME` if set),
`sessions/`, `archived_sessions/`, `.codex-global-state.json`,
`app-server-control/`, `tmp/superba-migrate.lock`, and Codex's
`thread-writer-locks/` (a session migration holds its `.coordination.lock` for the
whole write and only probes the per-thread locks, one at a time).

Superba data dir (`SUPERBA_DATA_DIR` or the platform data dir,
`superba_core::DataDir`):

| Path | Owner |
|---|---|
| `profiles.json`, `state.json` (generations, also the `handed_off` record), `journal/config/` | config |
| `state.lock`, `journal/switch/` | switch |
| `backups/first-write/`, `backups/switch/`, `backups/login-stash/` (encrypted), `backups/rc/` | config |
| `secrets/` (0600 key files when no keyring) | config |
| `secrets/chatgpt-sessions/` (disposable private Codex homes of the ChatGPT sign-in and limits helpers, removed when each ends; PR #20) | config (`chatgpt_home`), switch |
| `backups/editor/` (the file editor: an encrypted copy of the file each save replaces, `index.json` with the backups and the last save per home and file; GitHub issue 9; `agents/`: the global `AGENTS.md` before each save or clear on the Prompts page or `spb prompt`) | config (`codex_files::EditorStore`) |
| `backups/migrate-<id>/` (sqlite backup, rollout pre-images, ledger) | sessions |
| `app-sessions.json` (apps launched by Superba: pid, CDP port, start time) | appctl |
| `remote/` (per-host cache, journals) | remote |
| `logs/` | binaries |
| `cache/usage/` (usage reports per site, key fingerprint and range; no keys) | net |
| `cache/transports.json` (WebSocket / zstd checks per site, line, base URL and key fingerprint, with the time of the check; no keys) | switch |
| `cache/compaction.json` (remote compaction checks per site, base URL and key fingerprint, with the time and model of the check; no keys) | switch |
| `kept-model.json` (per Codex home: the `model` value a switch kept across a change of authentication and the generation that wrote it, user bug 58; per WSL distribution: the value and the distribution's `CODEX_HOME`, user bug 63) | switch |
| `imported-usage.sqlite3` (usage history imported from cc-switch / AI Toolbox: requests by the tool's own id, daily totals; numbers, model and provider names only) | switch |
| `cache/import/import-<uuid>/` (a private 0700 copy of another tool's database with pending `-wal` / `-journal` changes, removed right after reading) | import |
| `router/` (`config.json`, 0600 `secrets.json` and `runtime.json`, log, `compactions.json`: which member made each compaction item, by fingerprint) | router |
| `catalog/` (a downloaded, signature-checked settings catalog; unused while remote updates are off) | catalog |
| `selfupdate.json` (ETags and answers of the release check, last check time, skipped version, macOS backup to remove, the record of the last install attempt; no secrets), `downloads/superba-update/` (verified Superba packages and staging), `logs/selfupdate*.log` (the install attempts' steps) | versions |
| `codex-data.json` (per canonical Codex home: the folder its session data was moved to, the move id and time, old copies it could not remove), `codex-data-move.json` (the journal of a Codex data move in progress) | storage (`codex_data`) |

### Codex data location (GitHub issue 15)

Codex keeps every conversation as rollout files in `<CODEX_HOME>/sessions/` and
`archived_sessions/`; on Windows `CODEX_HOME` defaults to `%USERPROFILE%\.codex`
on the system drive. Superba → Data → "Codex session data" and `spb data codex
where|move <DIR>|restore [--dry-run]` put both folders on another local disk
(`superba_storage::codex_data`, orchestrated by `superba_switch::codex_data`).

- **Design: links, not a new `CODEX_HOME`.** The two folders are copied into the
  chosen folder and replaced in the Codex home by a directory junction (Windows;
  `FSCTL_SET_REPARSE_POINT` mount point, no administrator rights or Developer
  Mode) or a symlink (macOS, Linux) with the same name. `CODEX_HOME` and every
  path stay the same, so the desktop app, the CLI, IDE extensions, terminals
  opened before the move, the daemon and the app's "Run Codex in WSL" mode (it
  forwards the Windows `CODEX_HOME` through `WSLENV`) cannot disagree about where
  the data is, and nothing that stores absolute paths needs rewriting: Codex's
  `threads.rollout_path` (its thread list drops rows whose rollout does not exist),
  Superba's `state.json` keyed by home, migration ledgers and the editor index.
  Setting a user-level `CODEX_HOME` was rejected: running shells and editors keep
  the old environment and would write a second home, and all of the above would
  need rewriting. Both folders always move together: Codex archives with a plain
  `rename` from `sessions/` to `archived_sessions/`, which fails across volumes.
  Codex canonicalizes rollout paths and the sessions root alike before comparing
  them (`thread-store` `scoped_rollout_path`), and the sessions folders are not
  sandbox writable roots, so Seatbelt's refusal of symlinked writable roots does
  not apply. Every Superba walker (sessions scan, usage, turn activity, export)
  follows a linked root (`walkdir` follows root links); storage use counts what
  the links point to.
- **Move.** Refused while any Codex process of the home runs (app, app-server,
  CLI, IDE, daemon; listed by pid), while a switch waits for recovery, and when
  elevated; `state.lock` is held throughout. The destination must be a new or
  empty local folder (the data relocation's checks: absolute, not a system
  folder, local volume, write probe), outside the Codex home and Superba's data,
  without a `sessions` / `archived_sessions` component, with room for the data
  plus a reserve. Steps: journal → copy each file into staging next to the
  destination (size, mtime, SHA-256 of the copy read back) → re-inventory the
  source (unchanged) → publish the copies → create the links under temporary
  names → rename the old folders aside in the home and the links into place →
  read the data back through the links and compare → write `codex-data.json`
  (commit) → delete the old copies only if they still match the new data
  (otherwise kept and reported as leftovers). A marker
  (`<dest>/.superba-codex-data`, naming the home) keeps the links recognisable
  without the record. Moving back into the home and between two folders use the
  same steps. A link Superba did not create, a non-folder or an unreachable
  target blocks every move.
- **Failure and recovery.** Any error before the commit, cancellation during the
  copy or a crash (start-up `recover` runs `codex_data::recover` under
  `state.lock`) puts the old folders or links back and deletes only copies the
  move created (published copies only when the journal says so). A crash after
  the commit finishes the cleanup. If Codex created a folder during the swap, both
  are kept and the journal stays for the user.
- **Doctor.** `codex_data_unreachable` (danger: a link points to a missing
  folder, e.g. an unplugged drive; Codex cannot save conversations),
  `codex_data_pending`, `codex_data_leftovers`, `codex_data_moved`.
- Not moved: `state_5.sqlite` and the logs database (Codex's own
  `sqlite_home` / `CODEX_SQLITE_HOME` and `log_dir` cover them), and the desktop
  app's Electron data (MSIX: `%LOCALAPPDATA%\Packages\OpenAI.Codex_…\LocalCache`).

Shell rc marker blocks (`# >>> superba >>>` … `# <<< superba <<<`) and legacy-line
comments (`# [superba] export …`) are rendered by `superba_core::env` for both local
and remote writers.

Locally on macOS and Linux the block of every shell rc file (bash, zsh, POSIX
`sh`, fish; not `environment.d`, not a CRLF file) also carries a prompt hook
(`superba_config::env::rc`, lines from `# superba-hook` on). Codex with a personal
access token reads `CODEX_AUTHAPI_BASE_URL` only from its environment and shows
its sign-in screen when the variable is missing, so a terminal opened before the
switch, which never re-reads its rc files, would keep failing until it is closed.
The hook re-reads `<anchor>/shell-env` (`DataDir::shell_env_file`, `NAME=value`
lines, private mode, written after every applied or reverted env edit: a value,
an empty value for a clear, nothing after a restore) before each prompt (bash
`PROMPT_COMMAND`; zsh `precmd`/`preexec`; fish `fish_prompt`/`fish_preexec`) and
at start-up. At start-up it takes the file's value when there is one; at a prompt
it changes the variable only while it is empty or still the value the hook set
last (`_superba_set_<NAME>`), so an `export` typed by the user wins until the next
new terminal, and a clear unsets only what the hook set. A clear keeps a block
with only the hook, so terminals that were open before a later switch follow it
too; restoring the original files (`RestoreBaseline`, `spb uninstall`) removes it.
The env plan's scope note says which applies: `env.scope.open_shells` when a
shell file already carried the hook before this edit, otherwise
`env.scope.new_shells` (open terminals follow from the next change on).
Processes already running (Codex itself, editors, the app) keep their
environment, and Windows has no hook: there the switch says to open a new
terminal or set the variable in the open one (`switch.warn.pat_terminals_windows`),
and `spb doctor` reports a terminal whose `CODEX_AUTHAPI_BASE_URL` differs from
the value Superba persisted while the token is in use (`terminal_authapi_env`; the
app leaves this finding out, its own environment says nothing about a terminal).

## 6. Testing strategy

- **Unit tests** in each crate's `tests/` (public API) or `#[cfg(test)]` modules for
  private helpers. Pure logic (render, decision table, parsers, version gates,
  marker blocks) is tested exhaustively, including golden files for
  `config.toml` with comments, CRLF, CJK paths, MCP servers and plugins: everything
  except owned keys must stay byte-identical.
- **Isolation.** Nothing reads the real home: implementations take a `LocalContext`
  (`LocalContext::for_tests(tempdir)`), `MapEnv` replaces the process env and
  `ManualClock` replaces time. Tests never touch the real `~/.codex`, shell rc
  files, registry, keyring entries of real profiles, or running Codex/ChatGPT
  processes; they kill only processes they started, by PID.
- **Fakes.** `superba-switch` tests implement the component traits in-memory and
  drive plan/execute through every 7.1 rule and 7.2 path (cancel during countdown
  = zero writes, waiting turns, IPC failure, verification failure and rollback).
- **e2e (Linux).** `e2e/run.sh` (see `e2e/README.md`) drives the real desktop app
  (extracted Linux build) and the real Codex under Xvfb (`:173`–`:179`) with an
  isolated `HOME` (`/tmp/sbe2e-<n>` → `e2e/.work/<run>/home`), a random CDP port and
  `spb` / `superba` release binaries: legacy takeover with session migration,
  launch with CDP, hot switches of line and auth mode with the thread preserved,
  busy-turn handling (cancel, `--wait-turn`, `--force`), the unhealthy launch-time
  auth origin (rule 7) full restart, `codex exec` from a login shell, restore of
  the original configuration with reverse migration, the remote Docker test and a
  GUI smoke with a GUI-driven hot switch. Lines A/B/C are logging forwarders on
  `https://127.0.0.1:<port>` with a throwaway CA (Codex and Superba trust it
  through `SSL_CERT_FILE` / `CODEX_CA_CERTIFICATE`), so PAT works end to end. The
  private relay origin, key and app path come from the file named by
  `SUPERBA_E2E_ENV` only. Hooks used: `SUPERBA_APP_PATH` / `SUPERBA_APP_DIR`,
  `SUPERBA_APP_ARGS` (`--no-sandbox --disable-gpu --password-store=basic`), `HOME`
  (plus a private `XDG_RUNTIME_DIR`; no inherited `CODEX_*` / `XDG_*` / DBus
  variables), `SUPERBA_SECRET_BACKEND=file`, `SUPERBA_TEST_SITES` (a Krill-kind
  site whose lines are the forwarders); also available: `SUPERBA_DATA_DIR`,
  `SUPERBA_TEST_LINES` (`a=https://127.0.0.1:P1,...`, loopback lines added to the
  Krill site) and `KeyRef::Env` keys (`spb ... --key-env`).
- **Gates.** `cargo clippy --all-targets -- -D warnings` and `cargo test` must stay
  green per crate; `cargo fmt -p <crate>` on owned crates.

## 7. Platform matrix

| Concern | Linux | macOS | Windows |
|---|---|---|---|
| App discovery | deb `/usr/lib/chatgpt`, `.desktop` Exec | bundle ids `com.openai.codex` / `com.openai.chat` / `com.openai.chatgpt` with a `*Framework.framework` (26.10 ships `Codex Framework.framework`) and `app.asar` | MSIX families `OpenAI.Codex_*`, `OpenAI.CodexBeta_*`, `OpenAI.ChatGPT-Desktop_*`; `%LOCALAPPDATA%\Programs\{ChatGPT,Codex}`; then uninstall entries of the registry (HKCU / HKLM, both views: `InstallLocation`, else the folders of `DisplayIcon` / `UninstallString`) and the running app's executable |
| Launch with CDP + env | spawn + `setsid`, env in child | LaunchServices: `/usr/bin/open -n -a <bundle> --env K=V --args ...` (the app is its own TCC-responsible process and does not inherit Superba's environment); main pid found afterwards (spike S2) | AUMID activation (spike S3); env via HKCU only |
| CDP port | `--remote-debugging-port=0` + `DevToolsActivePort` | same as Linux (unverified) | reserved free port, verified after start |
| Hot switch | verified (26.1013) | pending S2; fallback full restart | pending S3; fallback full restart |
| Env persistence | rc marker blocks (with the prompt hook), `~/.config/environment.d` (re-login) | `launchctl setenv` + LaunchAgent + `~/.zshenv` block (with the prompt hook) | `HKCU\Environment` + `WM_SETTINGCHANGE` |
| Process / port owner checks | `/proc` (fail closed: a listener whose socket inode is not among the app's readable fds is a mismatch) | `lsof` | `GetExtendedTcpTable` (IPv4 + IPv6), ToolHelp |
| Graceful quit | SIGTERM, confirm before kill | `NSRunningApplication.terminate` | `WM_CLOSE`, confirm before `taskkill /F` |
| ssh client | system OpenSSH | system OpenSSH | `System32\OpenSSH\ssh.exe` (ssh-agent often disabled) |
| Keyring | Secret Service (file fallback when headless) | Keychain | Credential Manager |
| App update | verified `.deb` / `.rpm`, install command shown | Sparkle (the app's own) | MSIX from `windows-release.json` (persistent.oaistatic.com) or the Store CDN via store.rg-adguard.net (`superba_versions::winapp`); size / SHA-1 / manifest identity checked, `WinVerifyTrust` signer must be OpenAI's Store publisher (`CN=50BDFD77-…`, Microsoft Marketplace CA); opened with App Installer (`ShellExecuteExW` "open"), never `Add-AppxPackage`, never elevated (`superba_appctl::package`) |

Detection order on every platform (`superba_appctl::install::detect_installs`, the
first install is the default): `SUPERBA_APP_PATH` / `SUPERBA_APP_DIR`, the app
location of the settings (`Settings::app_location`: Settings → General → ChatGPT
app location, `spb app path <DIR>|--clear`; checked by
`SwitchService::check_app_location` before it is saved), the default locations
above, then the discovered ones. Every location is validated by `inspect_install`
(`resources/app.asar` next to the app's executable). The controller reads the
setting at every detection through its `AppLocationSource` (the profile store), so
switch planning, launch, the model catalog and doctor all see a change at once.

On Windows the Codex inside the MSIX package (`WindowsApps\…\app\resources\codex.exe`)
cannot be started by Superba (Windows refuses a package file to processes outside the
package). `superba_appctl::runnable` runs a copy with the same SHA-256: the app's own
(`%LOCALAPPDATA%\OpenAI\Codex\bin\<16 hex>\`, made by 26.1013–26.1111 only while the
app's "app-contained core" is off; 26.1111 turns it on by default on Windows builds above
26200 and on 26100/26200 from update revision 9278, and then runs Codex in place and makes
no copy), else Superba's own under `<data dir>/app-codex/<16 hex>/`, which it makes itself
the way the app does (`codex.exe` plus the helpers next to it, staged, verified, renamed,
older copies pruned). A `SUPERBA_APP_PATH` or app location inside a `WindowsApps` package
folder stands for its package family (the installed version is used); the app location
check refuses such a folder (`AppLocationCheck::StorePackage`), and doctor explains the
variable.

ChatGPT 26.1111 on Windows asks its app-server `windowsSandbox/readiness` again right
after every `codex-app-server-restart` (Superba's hot restart, the app's own first-start
Windows setup), often while its main process still refuses the call ("Hosted
AppServerManager identity is not ready"), and keeps that failure (`retry: false`), so the
composer refuses to send until "Try again". After a local hot restart and after a launch,
`superba_appctl::sandbox_recheck` leaves a script in the window that fetches a failed
readiness query of the app's query cache again (what "Try again" does), for 60 s / 10 min.

ChatGPT 26.1123 (Codex 0.173) lets one app-server at a time write a thread (a lock file
under `<CODEX_HOME>/thread-writer-locks`). Its restart IPC starts the new app-server
without waiting for the old one to exit (about 2 s), so the window's resume of the open
thread often fails ("already has an active writer") and the app shows "This is open in
another app" until "Retry". After a local hot restart `superba_appctl::resume_retry`
leaves a script in the window that calls that notice's own retry handler (found by its
React props), at least 3 s apart, at most 5 times, for 60 s.

ChatGPT 26.1209 no longer handles the window's `codex-app-server-restart` message: its
main process answers `"codex-app-server-restart" is not implemented in Electron.`, and
its windows restart an app-server through the app services the main process hands
them over a `MessagePort` RPC session (`appServices.appServerLifecycle.restart(hostId,
{intent, killCodexProcess})`, the same `connection.restart` in the main process). Those
services sit in the module that stores them (`setAppServices`), with no global handle.
`superba_core::codex::hot_restart_js` sends the message first and waits up to 1 s for
the main process's answer: a success or no answer (up to 26.1204 the answer comes once
the restart is done) keeps that route, any refusal other than "not implemented" is an
error, and "not implemented" makes the script find the app services
(`superba_core::codex::APP_SERVICES_JS`: the entry chunk among the page's module scripts
exports the Rspack runtime as `__webpack_require__`, whose module cache holds the
module with an `appServices` export; importing a module the page already ran returns
it without running anything) and call their `appServerLifecycle.restart`, waiting 2 s
for an early failure. The script reports its route (`superba_core::codex::RestartRoute`,
logged with "restart requested"); either way the controller then waits for the new
app-server as before, and a failure leads to the switch's rollback or full-restart
offer. Killing the app-server is no substitute: the window's local connection does not
come back. The same build also ignores the window's `quit-app` message (no answer);
the graceful quit over CDP on Windows (`superba_appctl::quit::quit_app_js`) calls the
app services' `desktopApplication.quit({})` (the same `app.quit()`) when the window has
app services, without waiting for its answer (the window can close before it comes), and
the page sends `quit-app` should that call fail (a build without it); without app
services it sends `quit-app` at once.

Platform code sits behind `cfg(target_os = ...)`, is kept small and commented, and
must compile on Linux. Linux is the reference implementation and the only platform
exercised end-to-end in CI at first.

## 8. Account data, router mode and account-display auth

### Account and usage data (standard endpoints only)

Superba reads account data only through standard, optional endpoints on the
selected line origin with `Authorization: Bearer <key>` (`crates/superba-net/src/
{account,org,fetch,cache}.rs`). A missing endpoint (404/405/501), a non-JSON or
foreign-format answer or a network error hides that piece of data and never blocks
switching; a 401 means the key is invalid; keys never reach logs, errors or cache
files.

| Data | Endpoint | Sites |
|---|---|---|
| Limit, used, remaining, plan, expiry (`LineProber::account_summary`, cached 60 s in memory) | `GET /v1/dashboard/billing/subscription` + `/v1/dashboard/billing/usage?start_date&end_date` (each falls back to the path without `/v1`); used = month-to-date `total_usage / 100`, remaining = `max(hard_limit_usd - used, 0)` | every key-based site |
| E-mail | whoami (its plan type is a constant and never shown) | Krill |
| Daily cost (`LineProber::usage_report`) | `GET /v1/organization/costs`, else the summed `cost_usd` of the usage API | Krill (`usage_api`) |
| Per-model usage | `GET /v1/organization/usage/completions?group_by=model` | Krill |

Krill allows 10 usage requests per hour per user, so usage reports are fetched only
on demand (`spb account --usage`, the usage view), cached on disk per (site, key
fingerprint, range) under `<data dir>/cache/usage/` for 10 minutes, and a 429 keeps
the saved report with a "rate limited" notice. `SwitchService::account` combines both
for a profile.

### Router mode (opt-in)

`superba-router` is a per-user loopback service; `superba-switch` owns its use
(`crates/superba-switch/src/router.rs`). Members are profiles
(`Settings.router.members`, priority order), each with its own site, lines (the
profile's priority, then the site's other lines) and key. While router mode is on,
the planner points the local Codex home at `http://127.0.0.1:<port>/backend-api/codex`
in API-key mode with the router token (`AuthReason::RouterMode`); remote hosts get the
direct resolution and the official login is never routed. `SwitchIntent::Router
{ enable }` turns it on or off through a normal switch (the flag is stored after
success); switching profiles moves the chosen profile to the front of the members
(a router reload, no Codex restart when Codex's own configuration is unchanged).
`SwitchService::router_watch` is one watchdog tick (20 s grace), active while the
local Codex home points at the router (`codex_routed`: its endpoint, or any earlier
port of it with the router token in `auth.json`): a router that stays down makes
Superba run a router-off switch to the applied profile (`router_fall_back`:
`SwitchIntent::Router { enable: false }`, write-only when it would need a full
restart, drifted keys kept except the routing keys). Router mode is stored as off
only when that switch succeeds, so a failed attempt is retried at a later tick.
Router mode never outlives its router (support ticket 16234). An uninstall
because no member is left (`Switcher::uninstall_emptied_router`: a member
deleted or changed, a site's providers withdrawn; the Router page's removal of
the last member) stores it as off too. While it is on but the router is gone
(`Switcher::router_gone`: the service is not installed and nothing answers), a
profile switch connects directly (`switch.warn.router_gone`) and stores router
mode as off after it succeeded; an explicit router-on switch, and a router that
is installed but down, still block with `router_unavailable`. A watchdog tick
that finds nothing routed and the router gone turns the stored mode off after
the same grace period (a note, Codex untouched). The Router page and the
sidebar's dot read what Codex uses (`codex_uses_router`), not the stored flag;
with the flag on and nothing routed the page's 关闭路由… only stores it as off,
like `spb router disable`.

**The router's port** (user bug 65; `superba_router::port`). A first
configuration gets a stable per-user port: the candidates are every port of
17000–19999 in a fixed order derived from the data directory's path (SHA-256;
stride 1009, so neighbours are far apart), those inside an OS ephemeral range
last (Linux reads `/proc/sys/net/ipv4/ip_local_port_range`, macOS the
`net.inet.ip.portrange.first/last` sysctls, Windows uses its documented
49152–65535), and the first one the router could bind now on `127.0.0.1` and
its WSL addresses is taken (Hyper-V's excluded port ranges refuse the bind).
It is stored in `config.json` and kept by every rewrite, reinstall and restart:
a port from `bind(:0)` is drawn from the ephemeral range every program's
outgoing connections use, and after a reboot another program could hold it
while the service manager kept restarting a router that could not listen. The
port moves only when another program (not a Superba router, `doctor::port_state`)
listens on it while the router is down (`RouterManager::port_to_leave`): the
watchdog, at the end of its grace period, asks `RouterControl::move_off_taken_port`
(store the next free candidate, restart the service, wait for it) and then
runs a router-on switch (`Switcher::router_repoint_impl`: `SwitchIntent::Router { enable: true }`
to the applied profile with the fallback's rules) that points Codex, and the
WSL distributions that follow this computer, at the new port; the tick reports
`RouterWatchState::Moved { from, to }`. Install / Restart (`RouterManager::enable`)
moves off a taken port the same way and `router_install` then points a routed
Codex at it at once. A tick that finds the router answering on another port
than Codex uses repeats that switch; until it succeeds the tick counts as an
outage, so the usual fallback follows after the grace period. Only when the
move fails does the watchdog fall back to direct mode. The WSL 2 NAT listener
binds the gateway on the router's current port, and the firewall rule names
no port, so it follows without another administrator approval.
In router mode `config.toml` keeps Codex's model name: the router maps names per
member. Codex chooses a model itself only when `config.toml` names none, and the
choice depends on the authentication: with a PAT it is the default of the
provider's own list (sorted by priority, the first entry shown in the picker),
with an API key (also through the router) Codex never reads that list and the
desktop app picks a default of its own (its fallback is `gpt-5.5`). So a switch
on the applied site whose destination sets no model and that changes the
authentication (PAT <-> API key, direct <-> router) writes the model Codex runs
with now and names it in the plan (`superba_switch::model_keep`, user bug 58;
preview reason "Keeps the model in use"); the value is Superba's
(`ConfigState::model_owned`, `kept-model.json`) and a later switch drops it
again when the PAT's own default is the same model. A WSL distribution that
follows the switch gets its own decision by the same rule (user bug 63): what
its Codex runs now (the model kept there, else the default its PAT gets from the
line its `config.toml` names, read with its own Codex version) against what its
destination gives it (routed = API key; a distribution that cannot reach the
router stays direct and keeps nothing); it is on the destination's site when its
line is one of the site's or it is routed while this computer runs that site.
This computer's kept model is never copied to a distribution, and a model of the
distribution's own is left alone. The plan names it per distribution
(`switch.warn.on_host`) and marks its preview row; `kept-model.json` records it
while the distribution's `config.toml` holds that value as a key Superba wrote
(`RemoteState::owned_paths`). With "Run Codex in WSL" the app's Codex in the
default distribution reads this computer's `config.toml`, so the local decision
is that Codex's, and the plan says so (`switch.models.keep_legacy_wsl`). A relay without capacity
for a model answers with a stream that ends in a retryable `server_busy`; that
stream has started, so the router passes it to Codex from its line and never
tries the member's other lines with it. The GUI shell runs a tick every 5 s while router
mode is on; `spb router watch` does the same from a terminal. Without either,
Codex waits on the dead loopback port ("Reconnecting...") until the service
manager restarts the router.

**Router line preference** (user bug 99). Overview line selection in router
mode promotes the selected line through `Profile::prefer_line` /
`set_line_priority`, preserving the other lines' effective order, then saves the
profile. The Providers page's drag order and `spb router line <provider> <line>`
use the same profile save and member rewrite. Ordinary `spb switch --line` also
builds its router update with the selected line, even when member order is
unchanged. The router reads a rendered `router/config.json`, not profiles.json:
`RouterManager::rewrite` saves that configuration and calls the existing admin
reload API, propagating reload failures. Reload replaces the `Arc<Generation>`;
requests/streams already holding an older generation continue on it. Its new
generation starts with empty sticky/breaker state.

The default breaker opens immediately on hard connection/stream failures or
after two consecutive soft failures (502/503/504 or edge interception). Backoff
starts at 5 s and doubles to 60 s; at expiry a request or the background health
probe (checked every second) decides recovery. If all eligible lines are open,
the earliest to reopen is attempted anyway. A successful backup remains pinned
for that conversation (idle TTL 2 h, refreshed per request); recovery alone
does not move an active conversation back. New/unpinned conversations try the
configured preference. Reload, idle expiry or capacity eviction clears a pin.
The UI explains this and displays the configured priority separately from
`RouterMemberView::last_route`: the latest response headers observed for that
member and the failed earlier lines, retained as an explanation after recovery.
Concurrent conversations can use different lines; this observation is never
used to decide which line a click promotes.

**Failover off** (PR #25; `RouterFailover::enabled`, `Tuning::failover_enabled`,
on by default and for configurations written before it existed). The Router
page's 「故障转移」 switch and `spb router failover on|off` save it like the
other failover rules (a reload, no Codex restart). Off, every ingress (Codex
HTTP and WebSocket, Claude Code, OpenAI, Gemini) gives a request one attempt:
the first of the usual order (`select::candidates`, `claude::route::attempts`),
that is its conversation's pinned line, else the first eligible line in member
and line order, **whether or not its breaker is open**. When it fails the
request is not tried on another line or member: Codex gets the answer it gets
today when every line failed (502 `router_unavailable` naming the line and its
error), and statuses outside the failover list are passed through as always,
so Codex's own retries go to the same line. Breakers, health probes, outage
reports and the Router page's line states work as before (a failing line is
shown down) but never move a request; failover counters stay at zero.
Retries on the same line are kept: a zstd body refused and resent plain,
ciphertexts left out and the body resent. Eligibility is not failover and
still applies (members that cannot serve the protocol, WebSocket, a compacted
conversation's owner); a WebSocket handshake that fails gets the router's 426
and Codex continues over HTTP on the same line. `count_tokens` asks the first
line only and estimates locally otherwise. Model tests name their line and are
unaffected. The admin status reports the running setting (`RouterStatus::failover`).

**Upstream transports per line** (user request 14). `LineProber::probe_transports`
checks a line without a billed turn: the Responses WebSocket by its handshake
alone (101 = supported, closed at once with a close frame; 426 or no upgrade =
not; 401/403/429/5xx = unknown) and zstd request bodies by one tiny invalid body
(empty model, no input, `max_output_tokens: 0`) sent plain, zstd-compressed and
as undecoded bytes (decoded when the compressed body is rejected exactly like
the plain one; 415 or a rejection like the undecoded bytes = not; identical
answers to all three = unknown). `SwitchService::line_transports` probes a
provider's lines at the base URL the router uses (missing or older than 24 h,
or all on Test), caches the results and, for a router member, rewrites the
router's `LineConfig::zstd` / `LineConfig::websocket` hints and the member's
WebSocket flag (Krill: unless every line refused; a compatible site: when some
line upgraded). The router then zstd-compresses Responses `POST` bodies of at
least 1 KiB that Codex sent uncompressed (Codex compresses only with a
ChatGPT-backend login and the OpenAI provider, so API-key mode never does) for
the lines `Tuning::upstream_compression` allows: `auto` (default) every line
not known to refuse zstd (probe `false`, or a refusal at run time), `probed`
only lines the probe confirmed, `off` none. It passes Codex's own zstd bodies
through, sends a body refused with 400/415/422 (on a line not confirmed yet,
by probe or by a 2xx to a zstd body, also 500/501) again uncompressed to the
same line and remembers a real refusal for 24 h; a ciphertext refusal of a zstd
body proves it was read and goes to the cipher logic without a plain resend.
Upstream WebSocket handshakes offer `permessage-deflate` (unless `off`;
Codex's own offer is never passed on and Codex's leg stays plain): when the
member agrees, `superba_router::ws_deflate` inflates its frames and deflates
the router's request frames (>= 512 bytes) below the relay, which reads plain
frames either way. `RouterStatus::totals` counts `deflate_websockets` and the
request bytes before and after compression (`upload_bytes`,
`upload_wire_bytes`). WebSocket handshakes skip lines that refused one (probe,
or a 426 met at run time, remembered for 1 h) and stay on the session's member,
otherwise the router answers 426 itself. Under the merged catalog the router
accepts the handshake before the first frame names the model
(`superba_router::ws_catalog`); once every line refused, it answers that handshake
with 426 too: Codex sends a turn again after a closed socket, but not the
`thread/sample` of composer predictions (seen with 0.178.0-alpha.5). HTTP/SSE
turns are not upgraded to an upstream WebSocket: Codex already opens a WebSocket per session whenever the
router accepts the handshake, a per-request socket would carry the same full
input plus a handshake, and the only gain (incremental `previous_response_id`
input) would need a per-session transcript that matches Codex's own
incremental-items logic exactly across failovers, or a conversation silently
loses context. The request log records how each body went upstream per
attempt (`RequestAttempt::compression`: uncompressed, zstd from Codex, zstd by
the router, zstd refused and resent; the answering attempt's value is shown in
the request detail); the transport (`RequestRow::transport`) is the same on both
legs.

**Remote compaction** (GitHub issue 3; `superba_router::compaction`,
`superba_switch::compaction`). Each member carries its
`MemberConfig::compaction` (native / unsupported / unknown): the profile's
choice (`Profile::compaction`), else a definite result of
`LineProber::probe_compaction` (Codex's own V2 request with a two-message
conversation; a few tokens; cached in `cache/compaction.json` 7 days, an
inconclusive answer 1 day; run by the provider page and `spb profile compaction
--check`, never by planning or routing), else Krill's built-in fact (native).
The router reads each Responses body (decoded zstd) and `response.create` frame
that contains the bytes `compaction`: a `compaction_trigger` (the request
compacts) and the SHA-256 fingerprints of `compaction` items. It learns the maker
of each compaction item from the answer's output item (and adopts an unknown
item for the member that answered a request carrying it successfully), kept in
`router/compactions.json` (20 000 fingerprints, 90 days). Routing: a known maker
→ only that member's lines, no failover to other members, 503
`compaction_owner_unavailable` when none answers; an unknown maker or a
compaction request → members not marked unsupported; none left → 400
`compaction_unsupported` with an explanation. A WebSocket socket stays on its
line, so a frame that must go elsewhere is not forwarded: the session is
re-pinned and the socket closed with 1012, Codex reconnects (its handshake
follows the pin) and resends; a refusal is an `error` event. Bodies are never
changed (no simulated compaction). Planning reads only caches and the rollout
index: it warns when the destination cannot compact (or was never checked),
names the router members compaction skips, and counts the conversations of the
last 7 days whose latest compaction was made by a provider on another site.

**Content another provider encrypted** (GitHub issue 11; `superba_router::cipher`,
`superba_switch::ciphers`). A Codex conversation carries opaque state only the
backend that made it reads: `reasoning.encrypted_content`, the payload of a
multi-agent `agent_message` (`amsg_…`), encrypted tool outputs (`notes` /
`history`), encrypted function-call arguments, compaction items, and with
output-token replay the `encrypted_content` of messages and tool calls. Codex
strips none of it for the built-in `openai` provider, and stores a sub-agent's
task as an `encrypted_content` part unless the provider marked the call's
arguments as plain (`encrypted_function_args: []`, which only OpenAI backends
send), so a sub-agent spawned on another provider leaves plain text where an
OpenAI backend expects its own ciphertext. Any move of a conversation between
providers — a direct switch, a failover, a reload that moves conversations to
the new first member — then gets `invalid_encrypted_content` on every turn. The
router reads the ciphertexts of each Responses body and `response.create` frame
(fingerprints, places), recognises a refusal (HTTP 400 / 422 / 502 JSON before
any byte reached Codex; a WebSocket `error` / `response.failed` before any
output) and what it names (item id, the ciphertext's first and last four
characters, the function-output wording), and neutralises byte-preservingly:
reasoning items go, an encrypted part holding plain text becomes `input_text`
with that text, a real ciphertext part or argument becomes a short note, an
item's own `encrypted_content` field goes, a compaction item is replaced by a
note only when named. On a refusal it neutralises what is named plus every
other non-compaction ciphertext the member is not known to read, remembers them
as refused by that member (`StatsHub::ciphers`, in memory, 100 000 fingerprints)
and sends the request once more (HTTP: at once, to the same line, never a
failover and no line is blamed; WebSocket: the socket is closed with 1012 and
Codex sends the turn again on a new one). Later requests to that member are
neutralised before they leave, so the conversation presents the same bytes
every turn. A member reads a ciphertext only when a request carrying it ended
with a completed response (a 200 whose stream fails reads nothing). A
sub-agent whose own task is a real ciphertext the member cannot read is answered
400 `encrypted_task_unreadable` instead. Each repair is a `RouteEventKind::
Ciphertext` event and a request attempt / log line. In direct mode Superba is not
in the path: the planner counts the conversations of the last 7 days last
continued on a provider of another "cipher family" (official and Krill share
the ChatGPT Codex backend; a compatible site is its own;
`switch.warn.ciphertext_elsewhere`, else `switch.warn.cross_site`), and the
overview names conversations whose latest turn stopped for it in the last 24 h
(the rollout index reads Codex's recorded refusal as `invalid_encrypted_content`;
`switch.overview.encrypted_refused`). No rollout is rewritten: a "repair this
thread" would have to rewrite every reasoning line and shift Codex's
`thread_history_*.sqlite` offsets, and the router repairs requests without it.

**Local budget** (user bug 35; `superba_router::limits`). Each proxied request
holds two sockets and a WebSocket session two for its life, and launchd starts
agents with a soft limit of 256 open files. The router sizes its budget from the
soft limit `L` it finds at start (after raising it towards 8192; the LaunchAgent
plist sets `SoftResourceLimits` / `HardResourceLimits` `NumberOfFiles` and the
systemd unit `LimitNOFILE` as well): `L/4` admissions (4 to 512) for proxied
requests (until the response body ends) and WebSocket sessions, at most `L/2`
inbound connections (at the cap the accepted connection waits for a place and
open connections stop keep-alive), and a capped idle pool per upstream host. An
idle keep-alive connection closes after `Tuning::inbound_idle_timeout_secs`
(150 s, longer than HTTP clients such as Codex's keep idle connections, so a
client never reuses one the router has just closed); only while 90 % of the
connection budget is in use do idle connections close after
`Tuning::pressure_idle_timeout_ms` (5 s), one at a time until the pressure is
gone, never one with a response in flight. A request that gets no admission within
`Tuning::busy_wait_ms` (2 s) is answered 503 `local_router_busy` with
`Connection: close` and `Retry-After`. `EMFILE` / `ENFILE` met while accepting,
connecting upstream, probing or opening the request log is local: the request
gets the same 503 naming the limit, no breaker counts it, nothing fails over,
and it is logged at most once a minute. `RouterStatus::local` (budget, in
flight, busy answers, file-limit errors, the last one) feeds
`RouterView::local`, `spb router status`, the doctor's capacity row and finding,
and the Router page.

**Claude Code ingress** (user request 79; `superba_router::claude`). The same
process and port serve Anthropic Messages under `/claude`
(`ANTHROPIC_BASE_URL = http://127.0.0.1:<port>/claude`,
`superba_router::claude::base_url`): `POST /claude/v1/messages` (streamed or
not), `POST /claude/v1/messages/count_tokens`, `GET /claude/v1/models[/<id>]`.
Codex's prefixes are unchanged. The token comes as a bearer
(`ANTHROPIC_AUTH_TOKEN`) or as `x-api-key`; errors are Anthropic-shaped
(`authentication_error`, `not_found_error`, 529 `overloaded_error` for a local
shortage, 502 `api_error` when no line answered).

- **Members and eligibility.** `RouterConfig::claude` names which router
  members serve Claude Code (same lines, keys, breakers, sticky table, budget
  and request log) and each one's Anthropic endpoint: a path below every line's
  origin (Krill's test relay `/codex`, DeepSeek `/anthropic`, GLM
  `/api/anthropic`; empty for Krill's `/v1/messages`) or full URLs per line;
  `/v1/messages` is appended. Native requests are passed through unchanged. A member without an Anthropic
  endpoint can serve requests through an enabled IR conversion; routed eligibility
  uses `RouterConfig::claude_eligibility`. A member can be
  reserved for Claude Code (`claude_only`): Codex requests skip it.
- **Routing.** Aliases first (`claude-haiku-*` → the model that serves
  Claude Code's own background ids), then the first matching route (exact or
  `*` pattern → targets in failover order, each with its upstream model name),
  else the eligible members whose model list names the model (the list Superba
  wrote, else the member's own `GET <base>/v1/models`, Anthropic or OpenAI
  shape, pages followed, kept 10 minutes), then members whose list could not be
  read. Stickiness by `X-Claude-Code-Session-Id` × model; failover before the
  first byte on connect errors, 502/503/504, 529 and edge interceptions; 4xx
  (429 included) and 500 pass through.
- **Per-provider adjustments.** `x-api-key` or bearer auth; `anthropic-beta`
  values passed, dropped, allow- or deny-listed; top-level `drop_fields`;
  `role: "system"` messages folded into user text for endpoints without
  mid-conversation system messages. The client's credential, `Accept-Encoding`
  and the router's internal headers are never forwarded; an unchanged body
  keeps its bytes.
- **count_tokens** passes through; a member answering 404/405/501 is estimated
  locally for a day (`claude::estimate`, about four ASCII characters or one
  CJK character per token).
- **Request log.** Every row carries `harness` (by the router token: Superba
  writes each harness its own derived token `sbs_…` for source `h:<harness>`
  or `h:<harness>@wsl:<distro>`, `superba_router::token::harness_token`; the
  `User-Agent` only as the fallback), `harness_version` (`claude-cli/<v>`),
  `protocol`, `requested_model` next to `model` (alias applied) and
  `upstream_model`, `session_id`, `turn_id` (`x-claude-code-prompt-id`),
  `agent_kind` (main / subagent / background from
  `x-claude-code-request-class`, `x-claude-code-agent-id`, `x-app: cli-bg`,
  else main when the request offers tools) and the host (`codex_host`).
  Claude Code sends the prompt id and request class only with
  `CLAUDE_CODE_GATEWAY_HINT_HEADERS=1` in its environment. Anthropic usage is
  normalised to the log's semantics (input = `input_tokens` + cache reads +
  cache writes). The log's schema is version 3; a log of an earlier build's
  format is not read and starts again (no migration before the first release).
- **Stats line.** Per-harness switch `StatsLineSettings::harnesses` (default
  Codex and Claude Code; the line itself stays off by default). Claude Code's
  main conversation only, on the final message of a turn (`stop_reason`
  `end_turn`, never `tool_use`): a `text_delta` appended to its last text block
  (the block's stop is held until `message_delta` shows the stop reason), a new
  text block when it ends without one, appended to the last text block of a
  whole answer. Later requests have it stripped from assistant text blocks (the
  `⚡` + U+2060 marker); thinking, redacted_thinking and tool_use are never
  touched. Turn totals: every request with the same prompt id.
- **Wiring** (`superba_switch::claude_router`). Claude Code's route (Claude Code
  → 连接与模型, `spb claude route direct|router`) can be the router once the
  router is set up; applying it writes `ANTHROPIC_BASE_URL =
  http://127.0.0.1:<port>/claude`, Claude Code's own harness token as
  `ANTHROPIC_AUTH_TOKEN` and `CLAUDE_CODE_GATEWAY_HINT_HEADERS=1` into
  `settings.json` (`superba_switch::claude::claude_router_route`). Every router
  configuration Superba writes carries the section, built from Claude Code's
  provider (first) and the router's member profiles with a native endpoint
  or enabled conversion; a provider that is not a router member joins as a Claude-only
  member; every model the provider's configuration names gets a route (the
  provider first, the others as failover); `claude-*haiku*` / `*sonnet*` /
  `*opus*` / `*fable*` map to the slot models. An apply through the router writes
  the section (and starts a stopped router) before `settings.json`; going direct
  writes the provider's values again and empties the section.
  `RouterManager::write_config` keeps a stored section for the members still
  there when a writer passes none. The Router page and `spb claude status` /
  `spb router status` list Claude Code's providers with
  “Via protocol conversion” for translated members and
  `ClaudeIneligible::NoProtocolRoute` when no enabled route exists.
  Uninstalling the router, removing its last member, or the watchdog (it also
  runs while only Claude Code uses the router: `Overview::claude_routed`) moves
  Claude Code back to its provider (route direct; `settings.json` rewritten, or
  Superba's keys taken out when the provider has no Anthropic endpoint) and says
  so (`RouterView::notes`, `RouterWatch::notes`); a router that moved to another
  port gets `settings.json` pointed at it again.

**Protocol conversion and Gemini** (`superba_router::translate`). Four codecs
(Messages, Responses, Chat Completions, Gemini) decode requests and streaming events
into a shared IR and encode them for the selected endpoint. There are no pairwise
translators. Same-protocol traffic bypasses the IR. The IR retains system content,
images and files, tool calls/results and their identities, stop/error states and
separate cache-read/cache-write usage. Opaque signatures and encrypted reasoning
are emitted only to their producer family. Responses namespaces and text-input
tools use stable function identities and a JSON string argument on other protocols;
the response codec restores their native form using the requesting tool definitions.

`translation.disabled` lists directional switches, for example
`[{"from":"messages","to":"chat"}]`. All twelve conversions default on; native
forwarding remains available. `RouterConfig::upstream_protocol` is the common
native-first capability decision. Remote `/responses/compact` requires native
Responses support and is never emulated. Translated Codex WebSocket turns use
HTTP upstream requests and a bounded continuation on the client socket.

Gemini clients use `GOOGLE_GEMINI_BASE_URL=http://127.0.0.1:<port>/gemini`:
`POST /gemini/v1beta/models/{model}:generateContent`,
`POST /gemini/v1beta/models/{model}:streamGenerateContent?alt=sse`, and
`GET /gemini/v1beta/models`. A router token in `x-goog-api-key` or `key=` authenticates
before routing; query credentials never reach upstream. Signed harness tokens
attribute requests to Gemini. `gemini.members` configures native `/v1beta` bases
and model lists (Krill has a default); every ingress can use those endpoints.

**OpenAI ingress for the other coding tools** (multi-harness §1–§3;
`superba_router::openai`). The same process and port serve OpenAI Responses and
Chat Completions under `/openai/v1` (`baseURL = http://127.0.0.1:<port>/openai/v1`,
`superba_router::openai::base_url`) for dsh, opencode, pi, ZCode, WorkBuddy and
other OpenAI-compatible clients: `POST /openai/v1/responses` (streamed or not),
`POST /openai/v1/chat/completions` (streamed or not), `GET /openai/v1/models[/<id>]`.
Codex's prefixes are unchanged (`/v1` stays Codex's alias). The token comes as a
bearer or as `x-api-key` (WorkBuddy sends both); neither reaches a member.
Errors are OpenAI-shaped. A Responses WebSocket is answered 426 (no tool needs
one: all default to HTTP streaming).

- **Members and eligibility** (`openai::config`). A request uses each member's native
  endpoint when available, otherwise an enabled IR conversion. Native defaults
  use each protocol's own endpoint (the `…/v1` base a tool would be given). Defaults:
  a Krill member serves Responses and Chat at `<origin>/codex/v1`; a compatible
  site serves Responses at its line base URL (what Codex uses); a member
  reserved for Claude Code serves neither. `RouterConfig::openai` (`None`: all
  defaults) overrides a member (`responses` / `chat` endpoints — a path below
  each line's origin, the line base, or full URLs per line — `drop_fields`,
  `models`) and the order. `RouterConfig::openai_eligibility(id, protocol)` →
  `superba_core::OpenAiIneligible::{NoResponsesEndpoint, NoChatEndpoint}` is the
  reason the router and tool pages show; a request no member serves is
  answered 404 `no_provider` naming each member's reason.
- **Routing** (`openai::route`). The members that serve the protocol, in the
  ingress's order; with more than one, those whose model list names the model
  (Superba's list, else the member's own `GET <base>/models`, shared cache with
  the Claude Code ingress), then unknown lists, then the rest — the upstream
  decides about a model nobody lists. A request waits at most 1.5 s for lists
  not read yet. Stickiness by the tool's session × model; failover before the
  first byte on connect errors, 502/503/504 and edge interceptions.
- **Responses** go through Codex's Responses path (`proxy::proxy_http` with
  `Ingress::OpenAi`): the same failover, breakers, compaction ownership and
  encrypted-content handling (GitHub issue 11), the request log and the
  Responses stats line; bodies are never zstd-compressed for these tools and
  `Accept-Encoding` is not forwarded (the answer is read for the log).
- **Chat Completions** (`openai::chat`, `openai::tap`): the member's model
  mapping, `drop_fields`, and the extra reasoning fields ZCode sends at once
  (`thinking`, `enable_thinking`, `reasoning`, `reasoning_effort`): a 400 / 422
  naming one sends the request once more to the same line without it, and it
  stays left out for that member. Usage is normalised (`prompt_tokens` include
  cached tokens; `prompt_tokens_details.cached_tokens`, DeepSeek's
  `prompt_cache_hit_tokens`, Moonshot's `cached_tokens`).
- **Request shaping** (`openai::shape`). dsh's `dsh_*` top-level fields (its
  session-log upload) never leave the router, including Codex HTTP and WebSocket
  paths, whether statistics are enabled or disabled. Codex HTTP bodies are
  inspected after bounded decompression; unchanged bodies retain their encoding,
  and unreadable bodies fail locally. Native WebSockets always terminate frames
  without per-message deflate so privacy shaping cannot be bypassed.
  On the OpenAI ingress, `store: false` is added to a Responses request that does not
  say (ZCode) and does not continue a stored response (`previous_response_id`),
  toward every member: Responses defaults to storing the conversation at
  upstreams that store (OpenAI, Azure, gateways), and every member serves
  Codex, which always sends `store: false`, so every member accepts it.
- **Request log** (`openai::meta`). Harness by the tool's own harness token
  (`RequestHarness::{Dsh, OpenCode, Pi, ZCode, WorkBuddy}`, ids `dsh`,
  `opencode`, `pi`, `zcode`, `workbuddy`), the `User-Agent` only as the
  fallback (pi's `session_id` header has Codex's name, so headers never decide
  the tool); version from the `User-Agent` (`deepseek-harness/…`,
  `opencode/…` and `opencode/<channel>/<v>/<client>`, `ZCode/…`, `WorkBuddy/…`;
  pi sends none). Session / turn / agent: dsh and pi `session_id`; opencode
  `x-opencode-session-id` (parent header → subagent); ZCode `x-session-id`,
  `x-zcode-trace-id` (turn), `x-zcode-session-type` / `x-zcode-query-source`;
  WorkBuddy `X-Conversation-ID`, `X-Conversation-Request-ID` (turn),
  `X-Agent-Type`; else the body's `prompt_cache_key`. Requests without tools
  are background work (titles). Upstream response ids (`resp_…`, `chatcmpl-…`)
  and request ids are recorded.
- **Stats line** (`openai::line`). Per-harness switch, off by default for these
  tools (`StatsLineSettings::harnesses`). Main conversation only, never
  structured output. Responses: the Responses tap's own injection. Chat: the
  chunk that ends the answer with `finish_reason: "stop"` is held until the
  usage chunk (or `[DONE]`), then the line goes into the final `delta.content`
  (a chunk of its own, or appended to that chunk's text); never when the answer
  calls tools or has several choices; a whole answer gets it at the end of its
  message. Later requests have it stripped from assistant messages on both
  protocols.
- **Seam for the switch service** (`superba_router::harness::route`): a tool's
  root URL, its protocol's ingress base URL and its harness token, as
  `superba_switch::claude::claude_router_route` is for Claude Code. The
  harness writers (t2) map their `HarnessId` with
  `RequestHarness::from_id(id.as_str())`.

Lifecycle, the same in `spb` and the GUI (both only through `SwitchService`):

| Step | `spb` | GUI | Service |
|---|---|---|---|
| members, install / repair | `router install [--member P]...` | Router page: add, reorder, remove (only saved while the router is not installed), Install / Restart | `router_install` (members = profiles; keys copied into the router's 0600 key file; nothing written when the program is missing; a reinstall keeps the stored port and token, unless another program holds the port: then the router moves and a routed Codex follows) |
| member profile deleted or re-keyed | `profile remove`, `key set --profile P` | Connection / Sites | `delete_profile` / `save_profile` rewrite the router's members and key file (`RouterControl::rewrite`, never starts the service); the last member cannot be deleted while Codex is routed, deleting it otherwise uninstalls the router |
| on | `router enable` (starts a stopped router first) | Turn on / palette "on" (starts a stopped router first) | `SwitchIntent::Router { enable: true }` through the normal plan / preview / execute |
| watch | `router watch` | shell, every 5 s | `router_watch` -> `router_fall_back` |
| off | `router disable [--uninstall]` | Turn off / palette "off" | `SwitchIntent::Router { enable: false }` (or `router_set_enabled(false)` when Codex is not routed) |
| remove | `router uninstall`, `spb uninstall` | Uninstall, removing the last member | `router_uninstall` (refused while Codex is routed); Superba's uninstall removes it after restoring |

The request log (`superba_router::store::Reader`, read-only, also while the router
is stopped) groups rows by session or by provider: `RequestGrouping::Provider` and
`StatsGroupBy::Provider` key a row by its router member (the profile that
answered: Krill, each custom site) and list the provider's lines under it
(`RequestGroup::lines`, `StatsBucket::lines`; a line key is
`provider_line_key(provider, line)`). The Usage page shows the current
profile and line names for them; `spb usage log --provider P` and
`spb usage stats --by provider` use the same grouping.

The service merges that log with the model requests in Codex's rollout files
(`superba_sessions::usage::UsageIndex`: `token_usage_record` per response, the
`token_count` fallback of older Codex, failed and stopped turns; incremental and
bounded, read-only, numbers and ids only), so the Usage page and `spb usage`
work without the router (`superba_switch::usage`). A rollout row gets the
provider Superba had applied to the local home at that time (generation
history) and a cost from the price table; a request both sources describe (same
thread, tokens and time window) is listed once, as the router's row
(`RequestRow::source`). Columns only the router measures (first token, TPS,
line, transport, HTTP status) are `None` on rollout rows. The router records
numbers only: no request or response headers or bodies are stored.

The program is found by `superba_router::manager::current_router_exe`: next to the
running `superba` / `spb`, next to its resolved path (symlinks), on macOS inside a
`Superba.app` beside it or in `/Applications` / `~/Applications`, then on the
`PATH`. `RouterManager::enable` refuses a missing program and, on macOS, a disk
image or App Translocation path (the service would lose its program).

### Codex inside WSL (user bug 45)

The Windows app can run the Codex of a WSL distribution in two ways: the
"Run Codex in WSL" desktop setting (the local host inside the default
distribution, below) and WSL connections, host ids
`remote-wsl:<encodeURIComponent(distro)>`, which start the distribution's own
`codex app-server` (`/usr/bin/bash -lc`, stdio, Codex 0.141+). Superba treats
every distribution with a Codex as a managed host of kind `HostKind::Wsl`
(`superba_core::wsl`, `superba_remote::wsl`):

- Discovery: `HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss` first
  (name, state, default; WSL 2 = `Flags & 0x8`; the `Version` value is the
  registration format, 2 also for WSL 1), `wsl.exe --list --verbose` (UTF-16LE
  output, decoded) as the fallback; utility distributions (Docker Desktop,
  Rancher Desktop) are skipped; `.wslconfig` gives the networking mode (`[wsl2]` over
  `[experimental]`).
- Transport: `wsl.exe -d <d> --cd ~ --exec /bin/sh -s` runs the same nonce-framed
  POSIX scripts as SSH hosts (hash-checked writes, journal, baseline, ownership,
  stash); `WSL_UTF8=1`; wsl.exe failures become `Error::Wsl`. The probe reads the
  app's view (`/usr/bin/bash -lc` with the interactive PATH) and the CLI's view
  (the user's login shell); app-server pids are the stdio ones started with
  `features.code_mode_host`. Env blocks go into the files both read (bash login
  files and the user's shell rc).
- Switching: WSL hosts follow this computer by default (`HostSettings::follows`),
  scope both (connection + settings filtered by the distribution's Codex
  version, no model catalog file; the model its Codex runs with kept by its own
  decision, user bug 63, see the router section); a distribution without Codex, or never
  written and without a baseline, is skipped with a note. Restore (original
  configuration) and uninstall also reach a distribution Superba wrote that no
  longer follows (its baseline is kept locally: `RemoteHosts::written`). Hot
  restart is the app's own: closing the stdio app-server makes the app respawn
  it with the new files.
- Stopped distributions (user bug 54): a switch never starts one (`wsl.exe -d`
  boots a stopped WSL 2 VM). The planner asks `wsl.exe --list --running
  --quiet` (`RemoteHosts::wsl_running`, starts no distribution) and probes only
  running distributions; discovery stays registry-only (cached 30 s, read again
  on an explicit refresh) and carries the last answer, a probe marks the
  distribution running. A stopped distribution worth coming back to (Superba
  wrote it, its last check found a Codex, or the user turned following on) is
  noted and, after a successful switch, recorded as pending in the host cache
  (`HostView::pending`: when, and the switch's intent); others get a short note.
  The next switch that finds it running updates it and clears the record; "Update
  now" on its page (`spb wsl update <distro>`) plans the intent for that
  distribution alone (`HostPending::request`), which starts it. Uninstall starts
  the stopped distributions Superba wrote. An unknown running state (WSL could
  not tell) keeps probing.
- Router mode from WSL: each consumer gets its own source token
  `sbs_<hex(source)>_<HMAC-SHA256(router token, "superba-router-source-v1\0" + source)>`
  (source `wsl:<distro>`), so the request log names the distribution
  (`codex_host`, from the internal `x-superba-codex-host` header, never
  forwarded). WSL 1 and mirrored networking reach `127.0.0.1`. WSL 2 NAT cannot,
  so `RouterConfig::wsl_listen` adds a listener on the distribution's default
  gateway (the Windows vEthernet (WSL) address, read from `/proc/net/route`)
  that accepts private peers and `wsl:` source tokens only and serves no admin
  API but `health`; reachability is checked from inside the distribution (bash
  `/dev/tcp` GET of `/_superba/v1/health`, instance id must match). When the
  Windows firewall blocks it, `spb wsl router-access <distro>` / the host page
  add one rule with an elevated `netsh` (UAC, per machine):
  `localip=<gateway> remoteip=LocalSubnet program=<superba-router.exe>`, on any
  local port (the router's port can move, user bug 65).
  Unreachable distributions stay direct with a note. An in-distribution router
  was rejected: it duplicates the members' secrets and state into every
  distribution, keeps the WSL VM alive, and splits the request log.
- Sessions: scans run inside the distribution; migrations run Superba's Linux
  `spb` inside it (`RemoteHosts::run_helper`: streamed in once per checksum to
  `~/.local/share/superba/wsl-helper/<sha256>/spb`, verified, run with the
  host's `CODEX_HOME`, progress lines streamed back), because SQLite locking and
  Codex's `flock` writer locks do not work over `\\wsl.localhost`. Backups and
  the migration history stay inside the distribution. The helper is
  `SUPERBA_WSL_HELPER` or `spb-linux-<arch>` next to the program; the MSI
  ships `spb-linux-x86_64`, a static musl build
  (`scripts/release/build-musl.sh`).
- CLI: `spb wsl list` (state, pending updates), `spb wsl router-access <distro>`,
  `spb wsl update <distro>`, and `wsl:<distro>` as a host shorthand
  (`spb remote ...`, `spb sessions --host wsl:<distro> ...`).

"Run Codex in WSL" (`runCodexInWindowsSubsystemForLinux`, user bug 54 (b);
`superba_core::wsl::runs_codex_in_wsl`): the `[desktop]` table of the Windows
`config.toml` (else the not yet migrated top-level key of
`.codex-global-state.json`) turns it on; the app then runs its local app-server
as `wsl.exe -d <default distribution> --cd <dir> --exec /usr/bin/bash -lc 'set -m;
/bin/bash -c '… CODEX_SQLITE_HOME="$HOME/.codex/sqlite" exec "$(wslpath -u
'%CODEX_HOME%\bin\wsl\<16 hex>\codex')" … app-server …' <&0 & …; wait …'` (a
process-identity wrapper around its own Linux Codex copied out of the package; seen
in the test VM), with `CODEX_HOME` = the Windows Codex home forwarded by `WSLENV`
(`CODEX_HOME/p` → `/mnt/c/Users/<u>/.codex`). So that Codex reads **this
computer's** `config.toml` and `auth.json` (the local switch, restore and settings
already write them; only its SQLite index and plugin caches live in the
distribution), and:

- the planner says so on local switches; router mode is refused
  (`BlockReason::RouterFromWslNat`) when that distribution does not reach Windows
  on `127.0.0.1` (WSL 2 behind NAT: use mirrored networking or turn the setting
  off); WSL 1 and mirrored networking are routed like Windows;
- the `wsl.exe` child of the app main running that command is the app's
  `AppServer` (`superba_appctl::procs::is_wsl_app_server`), so hot restarts wait
  for it and verification checks it; it sees `CODEX_AUTHAPI_BASE_URL` only when
  `WSLENV` names it, which is what Superba reports for it;
- PAT mode: while Superba persists `CODEX_AUTHAPI_BASE_URL` in `HKCU\Environment`
  in this mode, `WSLENV` names it too (`EnvLocation::WslEnvForward`, added once,
  removed with the value or when the setting is off, the user's own entries
  kept; a full app restart passes it on, as for the variable itself);
- the distribution's own probe does not count that app-server or its wrapper
  (`…/bin/wsl/<hash>/codex` from the Windows home, `CODEX_SQLITE_HOME` in the
  wrapper's command), so the distribution is a host only for its own CLI and the
  app's WSL connection; `spb wsl list` names the distribution the app runs
  Codex in.

### Saved ChatGPT accounts (GitHub PR #20, issue #21)

Several official ChatGPT logins can be kept, compared by their Codex limits
and switched between (Providers → Official ChatGPT login, the Overview's
provider menu, `spb chatgpt list|add|save|use|remove|quota`).

- **Store.** An account is an entry of the local home's encrypted login stash
  (`backups/login-stash/local-<hash>/<identity>.enc` + `index.json`, §9): the
  stash was already keyed by login identity, so the single "saved login" of
  0.1.1 is read as one account without a migration (`LoginStashInfo` gained
  optional `plan_type` and `added_at`; `stashed_at` stands in for an old entry's
  first-save time). The index's `latest` stays the login a plain official
  restore (`RestoreTarget::Official`) brings back; adding or saving an account
  moves it only when none is set. `ConfigEngine::login_accounts` lists them
  (metadata only, the one the live `auth.json` holds marked `active`);
  `save_login_account` (an explicit save also lifts the home's "signed out of
  this login" mark), `load_login_account` (exact identity), `remove_login_account`
  (refused for the live login) and `store_rotated_login` complete it. Every
  credential write (apply, rollback, recovery whole; saves; the rotated-token
  publish) takes `backups/login-stash/credentials.lock`. A stash of an older
  copy of a login never replaces a saved copy with a newer `last_refresh` (its
  refresh token would be dead).
- **Switch.** `RestoreTarget::Account { identity }` plans like the official
  login with `ResolvedMode::ChatGptAccount { identity }`: plans carry only the
  identity; the engine decrypts that login while it renders, keeps the live
  file when it already is that login, otherwise stashes the outgoing login and
  writes the chosen one (a foreign API key in `auth.json` raises the usual
  owned-key conflict). It is local only: an explicit remote target is refused,
  WSL distributions and followers do not follow. A different account while the
  app runs is a full app restart (`FullRestartReason::AccountChanged`, rule 3 of
  `decide_local`), so the app signs in again; preview, countdown, turn checks,
  verification and rollback are the ordinary ones.
- **Helpers.** Sign-in and limits run Codex's own client: `codex app-server`
  (the newest runnable Codex of the environment monitor's snapshot) with
  `CODEX_HOME` set to a private, disposable directory under
  `secrets/chatgpt-sessions/` (`superba_config::chatgpt_home`, 0700, removed when
  the helper ends, leftovers swept), file credentials, plugins, bundled skills,
  analytics, feedback and update checks off, Superba's own credential and
  endpoint variables removed. Adding an account sends `account/login/start
  {type: chatgpt}` (the page must be HTTPS on an OpenAI sign-in host), waits for
  its `account/login/completed` (15 min) and saves the login Codex wrote; the
  current connection is not touched. A limits read sends
  `account/rateLimits/read {excludeResetCreditDetails: true}` and, only when no
  plan was reported, `account/read {refreshToken: false}`: nothing is consumed
  or redeemed. Windows are recognised by `windowDurationMins` (300, 10080) in the
  `codex` bucket of `rateLimitsByLimitId` (else `rateLimits`); a window that is
  not reported is absent, never 100 %. Tokens Codex rotated during a read go back
  through the compare-and-swap (`store_rotated_login`: the saved copy only while
  it still holds the old tokens, the live `auth.json` only while it is still
  byte-identical, staged and re-checked like every write of it). The active
  account is read from the live file; when that login is about to be renewed
  (access token expiring within 5 min or `last_refresh` older than 7 days) and a
  Codex process uses the home, the read is postponed (`Error::Locked`) so the
  two never race for the single-use refresh token. One helper runs at a time
  (`chatgpt::Gate`), none while `execute` / `recover` run (they take the gate
  exclusively; a read during a switch is postponed). Payloads are never logged.
- **Timer.** The GUI reads every saved account every 60 s on every page and
  while hidden in the tray (`superba_gui::quota::QuotaBoard`, ticked from
  `run_cadence`): one read at a time, none while a switch is planned or running
  or a sign-in waits, never two for one account; a failure keeps the last limits
  with their time and retries after 1, 2, 4, 8 then 15 min; a postponed read
  comes back after 10 s; a manual refresh runs next. This is the one timer
  besides the router watchdog and the notification watcher that starts a
  process (§11, user request 34): only when accounts are saved, one short helper
  per account and minute.

### Account-display auth (not implemented)

A planned auth mode shows the Krill plan, usage and name inside the app by
wrapping the API key in an unsigned ChatGPT-style JWT and pointing the app shell at
a localhost forwarder. The contracts leave room for it: a new `AuthMode` variant
(behaviour exposed through its methods, including its `AuthFamily`), a matching
`AuthShape`, rendering in `superba-config`, and `ResolvedEndpoints` with a loopback
`Origin` (already accepted over http). The forwarder's lifecycle (start, keep alive
while the app runs, verify, recover) is a side effect that pure rendering cannot own;
it would get its own `AuthRuntime`-style trait (`prepare` -> prepared material +
handle, `release`) in a new crate, called by `superba-switch` during execution, so
planning stays side-effect free.

### Provider import from other tools

`superba-import` reads the Codex providers of cc-switch (`~/.cc-switch/cc-switch.db`,
schemas 1 to 20, or `config.json` v1 / v2; the `app_paths.json` data-dir override)
and AI Toolbox (`<app data>/com.ai-toolbox/ai-toolbox.db`, JSONB documents, schemas
4 to 29; `AI_TOOLBOX_DATA_DIR`, `app_paths.json`) without writing to them:
rollback-journal databases are opened `mode=ro` in one read transaction, WAL
databases `immutable=1` when their WAL is empty and otherwise from a private copy of
the database and its WAL (header compared before and after, `quick_check`), a hot
journal likewise. An unknown layout or JSON version is skipped with a reason; a
newer schema whose provider table is unchanged is read with a note. `preview` maps
each provider (Krill line origin -> the Krill preset on that line, else a custom
site with its lines and model map), finds conflicts with existing profiles (same
name, same address) and pre-selects the importable ones; `plan` turns selections
(skip / rename / update) into sites and profiles. `superba-switch` re-reads the
sources for an import (keys never leave the service) and saves through
`save_site` / `save_profile` (secret store, router member resync); Codex is never
touched.

The same databases hold the tools' **usage history** (GitHub issue 1;
`superba_import::usage`, `superba_switch::usage_import`): `proxy_request_logs`
(one row per request, stable `request_id`, `app_type`, tokens, the tool's
`total_cost_usd`, `data_source` = its proxy or its reading of Codex's session
files) and `usage_daily_rollups` (totals of pruned days). Columns are detected
per database; only Codex rows are read; token semantics are normalised (cc-switch
`input_token_semantics`, AI Toolbox fresh input). `SwitchService::import_usage`
previews (counts, date range, recorded cost, rows covered by Superba's own
rollouts, other apps) or adds them to `<data dir>/imported-usage.sqlite3`,
keyed by (tool, request id) or the rollup's key, so a second import adds only
what is new; session-derived rows are imported only for threads the rollout
index does not know, session totals only for days before its oldest row. The
Usage page and `spb usage` merge imported requests like rollout rows
(`RequestSource::CcSwitch` / `AiToolbox`, ids below `-2^62`, filter
`RequestQuery::source`), and daily totals into the statistics only.

### Coexistence with other configuration managers (GH#5)

Superba owns exactly what its current generation wrote: the `last_written` keys,
the `auth.json` credential while that generation wrote a token credential, and
the `CODEX_AUTHAPI_BASE_URL` value the env persister set. Types in
`superba_core::ownership`.

- **Detection** (`superba-config`). `ConfigState::drift` (owned keys whose live
  value differs from what Superba wrote), `ConfigState::auth_drift` (the
  credential, compared with `authjson::credential_digest`: PAT, API key,
  `auth_mode` and the login identity, so AI Toolbox merging its key into the PAT
  form or cc-switch deleting the file count, a reformat does not; the shape shown
  is `authjson::drift_shape`). While Superba owns nothing (its current
  generation restored or handed off), `ConfigState::since_release` /
  `since_release_auth` list what changed since that write. `EnvReport::superba_value`
  is the value the persister set (`env-state.json` `written`).
- **Attribution** (`superba_import::detect`, read-only like the import). Each
  tool scores on its store (its current Codex provider uses the live address or
  key: strong; another provider: weaker; an applied ChatGPT account only when it
  is the signed-in e-mail) and its markers (AI Toolbox: `#:schema none`,
  `ai-toolbox-codex-model-catalog.json`, its gateway key and `/openai/v1`
  loopback address; cc-switch: the key as `experimental_bearer_token` with
  `auth.json` removed, `cc-switch-model-catalog.json`, `PROXY_MANAGED` / port
  15721, the first-write backup `.source` under `~/.cc-switch/backups/`).
  Otherwise: a ChatGPT login alone is `CodexLogin`, only the app's own keys
  (`model`, efforts, `service_tier`) `CodexApp`, else `Unknown`.
- **Overview and monitor** (`superba_switch::ownership`). `Overview::external`
  joins drift, credential and env drift (the persister is asked on the first
  overview and when the files' hashes change, never on a timer: macOS asks
  `launchctl`), attributed once per state of the files (`OwnershipCache`).
  The GUI's 5 s overview poll is the background monitor; `spb status` and `spb
  doctor` (`external_change`) show the same.
- **Before every write.** The renderer refuses unanswered drift of a key and,
  for token switches, of the credential (`Error::Conflict`); the planner turns
  it into `PlanChoice::OwnedKeyConflict { conflicts, auth, source }`. Answers go
  into `SwitchRequest::key_resolutions` per path (`auth.json` is
  `AUTH_JSON_PATH`); `ALL_CHANGED` (`*`) answers everything (take over),
  expanded by the planner against the state it read. A ChatGPT login is never a
  conflict for a switch (it is stashed first). Because `apply` re-renders from
  the live files, a change made between plan and write fails the apply safely.
- **Restores keep.** For Original / Official / Generation / Release
  destinations the planner answers `KeepCurrent` for every unanswered change
  (`ownership::keep_external`) and warns which were kept and by whom; the
  renderer keeps a changed credential by default for them. An apply that only
  releases ownership is committed even when no file changes
  (`ApplyPlan::releases_ownership`). The env persister's clear / restore leave
  locations whose value changed since it set it (`env.scope.kept_changed`).
  The router fallback writes nothing when the credential or `model_provider`
  was changed by someone else, and `codex_routed` is false for a non-`openai`
  provider.
- **Hand-off** (`SwitchIntent::HandOff { to }`, `ResolvedMode::Release`):
  rendered like an Original restore with provider `openai` kept, everything
  changed kept, no session migration, `RestartKind::None`; the generation records
  `handed_off` (`ConfigState::handed_off`) and keeps the post-apply copies of both
  files; the generation before it is what Superba had written (point-in-time
  restore). The next profile switch is a new takeover (fresh baseline = the other
  tool's configuration), so a later restore returns to it. Verification never
  sends a kept foreign credential anywhere (`PlanContext::kept_foreign_auth`).

### Editing Codex's files by hand (GitHub issue 9)

Settings → Edit Codex files (`superba_gui::pages::settings::files`) and `spb
config edit|check|backups|restore` edit `config.toml` / `auth.json` of the local
home, a remote host or a WSL distribution through four `SwitchService` methods
(`superba_switch::files`):

- **Open** (`codex_file`): the bytes and their hash, the keys Superba owns there
  (`ConfigEngine::owned_keys`; a host's `last_written`), whether it owns the
  credential, and a `FileSchema` for the check: the Codex versions reading the
  home (`local_consumers`: app-bundled Codex and CLI; the host's Codex from
  `RemoteHosts::read_codex_file`, which reads it with the probe) and the
  settings catalog of that OS. A pending config journal, an unreadable file or
  non-UTF-8 text make the document read-only.
- **Check** (`superba_config::codex_files`, pure, the same code in the GUI, `spb`
  and the service): TOML (`toml_edit` spans) / JSON (`serde_json`, plus a small
  span scanner) syntax with line and column; `config.toml` keys against the
  catalog with the settings engine's `key_support` / `validate_value` (all
  consumers missing = unknown key, deprecated / removed / legacy = warnings,
  a wrong type = an error that needs `force`; unknown tables are reported once,
  free-form tables are not descended); `auth.json` fields and types, a file
  without credential, partly changed placeholders. Messages never quote values.
  `format` tidies `config.toml` by normalising only `toml_edit` decor (key
  prefixes, ` = `, trailing comments, one blank line before headers) and refuses
  any result that parses to different data; `auth.json` is `serde_json` pretty.
  `Masker` replaces secret string values of `auth.json` (names with `token`,
  `key`, `secret`, `password`) by stable placeholders and puts them back.
- **Save** (`save_codex_file`): under `state.lock` (never during a switch),
  refused while a journal is pending, when the hash differs from the one opened
  (`Error::Conflict`), on a syntax error, and without `force` on a catalog
  error. The replaced file is sealed into `backups/editor/` first
  (`EditorStore::backup`, the vault's key); then the local file is staged and
  renamed after a second hash check (`codex_files::write_file`, auth.json 0600,
  config.toml keeps its mode, symlinks written through), or the host's file is
  replaced by the remote write script (per-home lock, compare and swap against
  the bytes opened, a backup in `<CODEX_HOME>/.superba/backups/edit-<id>/`, no
  first-write capture and no marker). The save is recorded
  (`EditRecord`: home, file, time, hashes).
- **Ownership (GH#5).** A save never touches `state.json`: Superba's owned keys
  and credential stay what its last switch wrote, so a managed key the user
  changed is ordinary drift. `Switcher::change_attribution` names the editor
  (`ChangeSource::SuperbaEditor`) when every drifted part is in a file whose hash
  is the editor's last save; the GUI lists it as a quiet to-do, never opens the
  GH#5 dialog by itself and offers "Keep my edits, stop managing" as the
  hand-off. The planner asks before a switch writes over it, restores keep it.
- **In effect (GH#4).** `RuntimeView::edited` carries the last local save when
  it is later than the applied generation; `runtime::effect_with_edit` counts a
  consumer started before it as running the previous file. The save's result
  carries the runtime view (local) or a reconnect note (remote).
- **Backups** (`codex_file_backups`, `codex_file_backup`): the editor's (all
  homes) plus, for the local home, the switch pre-images on disk
  (`switch-g<generation>-<file>`) and the first-write originals
  (`original-<file>`), newest first; a restore is a save with
  `SaveReason::Restore` (and a backup of its own).

### Prompts: developer instructions and the global AGENTS.md

The Prompts page (`superba_gui::pages::prompts`) and `spb prompt
show|set|clear|backups|restore` edit the two prompt texts Codex takes from its
home; `model_instructions_file` and the base prompt are left alone. Shared
types and wording are in `superba_core::prompts`; the service adds `prompts`,
`save_agents_md` and `agents_md_backup` (`superba_switch::prompts`).

- **Developer instructions** (`developer_instructions`) are an ordinary Codex
  setting kept per profile: the page saves the provider's profile like the
  Settings page does and hands an applied provider to the switch flow (preview,
  then a hot restart); `spb prompt set developer` is `edit_settings`. Clear
  stores `SettingEntry::Unset`, so the key is removed, never left empty. The
  settings engine writes it (pre-images, drift, the original back when a
  profile stops managing it), WSL distributions that follow this computer get
  it, remote hosts through Sync settings. Codex inserts it as a developer
  message when a thread starts (open threads keep theirs). ChatGPT's own
  `thread/start` passes its own `developerInstructions`, which take the place of
  `config.toml`'s, so the page points app users to `AGENTS.md`.
- **The global `AGENTS.md`** (`<CODEX_HOME>/AGENTS.md`, this computer only):
  `superba_config::prompts` reads it like Codex (links followed for display,
  `AGENTS.override.md` read instead when it has non-blank text,
  `project_doc_max_bytes` or 32 KiB as the budget; Codex never truncates the
  global file but warns when the combined instructions exceed it) and writes it
  under `state.lock` only when the file still has the hash it was read with,
  never through a symbolic link or over a non-regular file, as UTF-8 without a
  byte order mark (CRLF kept), at most 256 KiB, never blank. The file replaced
  or deleted is sealed into `backups/editor/agents/` first
  (`EditorStore::agents_backup`, 50 kept); the new bytes are staged and renamed
  after a second hash check (`fsx::stage` / `publish`, its mode kept, else
  0644). Codex reads the file again before each request, so no restart is
  needed. Remote hosts and WSL distributions keep their own `AGENTS.md`.

### The app's speed menu with API keys

The desktop app offers its speed menu, reads `service_tier` and sends the chosen
tier only for a ChatGPT, personal-access-token or Bedrock sign-in. With the API key
Superba writes it sends no tier at all, even though Codex itself would. Turning that
around without touching the app's files (`superba_appctl::speedmenu`):

1. **Plan, once per app build** (`plan`, cached per renderer-archive stamp under
   `cache/speed-menu/`). The renderer ships in `app.asar` up to app 26.1120; from
   26.1123 on, `app.asar` holds only the main process and the renderer is in
   `webview.asar` next to it, with the same `webview/...` paths inside
   (`speedmenu::renderer_archive` takes that file when it exists). The renderer
   is an Rspack build: each chunk under `webview/assets/` exports `__webpack_modules__ = {id(e,t,n){...}}`; in app 26.1120
   some chunks write `{id:(function(e,t,n){...})}` instead (6 024 of 56 634 factories,
   one form per chunk). An entry chunk (`webview/assets/<id>.js`, the runtime) starts
   with its own table, `var e,a,...,i={id(e,t,n){...},...}`, which the runtime calls
   directly without assigning it, so its modules cannot be swapped: a gate found in one
   of them is not patched ("module … is in an entry chunk"; app 26.1209 moved the
   `appServices` setter there, and before plan version 4 the whole plan failed with
   "cannot split webview/assets/348410….js"). Chunks holding the anchors are read from the asar (`asar`,
   ~0.5 s for 760 MB) and split into factories with a small lexer (`jslex`). The
   fingerprint is what `Function.prototype.toString` returns in the page: the method
   with its key, or the function without key and parentheses; the patched copy goes
   back in the factory's own form. The split equals that text for every factory (app
   26.1106 checked against V8; 26.1111, 26.1120 and 26.1201 to 26.1209, entry tables
   included, against a JavaScript parser). Four
   rules find the gates (UI access, requirements, configured tier, chosen tier; in
   26.1120 the configured tier's call also passes the thread's model provider, read
   from the same manager; from 26.1201 the requirements read is an exported function
   of its own module). Each must match in exactly one module, in every copy of
   it; a module ships in several chunks, minified differently in each, and every
   copy becomes a variant. App 26.1212 (plan version 7) changed two things the rules
   read: its bundler calls the exports of the app's own modules as `m.f(...)`, no
   longer `(0,m.f)(...)` (calls into CommonJS packages such as React keep that
   form), and the composer's sign-in check became a function of its module
   (`function s(e){return"chatgpt"===e||"personalAccessToken"===e||...}`) that the
   hook calls once per sign-in method and memoizes, so the UI-access rule now
   patches where the hook takes the value (`let E=(l||allow(h,y))`). The rules
   accept both call forms and both shapes. 26.1212 also remembers a speed per model
   (`composer-speed-by-model`) and brings it back when the composer switches to that
   model only for those sign-ins; a fifth gate (`GateKind::ModelSpeed`) does the same
   for the API key, patched with the four where the build has it. The same access
   decides the Speed row 26.1212 added to Settings › General. App 26.1215 (plan
   version 8) writes the hook's default host as the literal `"local"`
   (`p=e?.hostId??"local"`, before an identifier), which the UI-access rule now
   accepts. Plans last checked on app 26.1215.22330 and 26.1212.21740 (Linux); the
   window run on 26.1215.22330 on Linux. A patch keeps the original
   condition and adds `|| globalThis.__superbaSpeedMenu.allow(host, method)`. The
   page policy is true only for host `local` with `apikey`/`apiKey`. Copilot checks
   stay in front. Anything unexpected means no plan, and the app runs unchanged.
2. **Attach before the first document** (`attach`). Right after the spawn, Superba
   waits for `DevToolsActivePort` (~0.5 s), checks the listener owner and connects to
   the browser endpoint with `Target.setAutoAttach {waitForDebuggerOnStart}`. The
   window's page appears paused about 3 s after start. For it, `Page.enable`,
   `Page.addScriptToEvaluateOnNewDocument` and `Runtime.runIfWaitingForDebugger` are
   sent back to back, because a paused target answers nothing until it runs. Other
   targets are resumed and detached. A page waits for the plan at most 10 s.
3. **Swap at registration** (`hook.js`). The Rspack runtime registers factories with
   `table[id] = factory`. A non-enumerable `Object.prototype` accessor per planned id
   sees that first assignment. If the factory's source length and FNV-1a hash are a
   planned variant, the table gets the patched copy (an own accessor that keeps it
   when another chunk registers the module again), and the prototype accessor is
   removed. Otherwise the value is stored as the assignment would.

The session settles when the page reports every planned module patched (~2 s), or
after 90 s. Pausing then stops, and the connection stays open while the Superba
process runs, so reloads get the script too. Offered tiers come from each model's
`service_tiers`: without a catalog file from Codex's bundled list, with one from the
provider's list. `Settings::app_speed_menu` (default on) turns it off; the Models page
then shows `SpeedEffect::AppForcesStandard` again instead of `AppMenu`. While it is on and a
desktop app install is detected, a Krill profile with a key gets a catalog file from Krill's
native list (`CatalogReason::AppSpeedMenu`: the gpt-6.1 models and Ultrafast, which Codex's
bundled list lacks), and tier-suffix model names are not used (`suffix_applies(.., app_menu)`):
the tier goes as `service_tier`. Without a desktop app, `AppSpeedMenu` is not a catalog reason
(so CLI-only Krill users do not get a frozen model list or a warning on its own, while
`suffix_applies` still receives `app_menu`); other catalog reasons (overrides, provider picker,
Ultrafast, mixed models, persistent budget) use the terminal Codex (`superba_core::terminal_cli`,
chosen by `superba_switch::models::catalog_consumer`) as the catalog's consumer for generation,
preflight, start-up checks and `ModelsView`. If a desktop app install is detected, its bundled
Codex stays the sole consumer and never falls back to a terminal CLI.

**Forced composer predictions** (`Settings::app_predictions`, default on) use the
same plan, script and attach as a second patch set (`speedmenu::PatchSet::Predictions`;
the cached plan holds both sets, a launch selects with `PatchSets`). The app's
"predict the next message" (codename cumberbatch) is gated in the renderer by the
hashed Statsig gate `4290031608`. Three checks are rewritten to `(check||gate(id))`,
each on its own when it matches in exactly one module (app 26.1103 to 26.1215): the
"Show predictions" Settings row (from 26.1201 an atom that reads the gate and then the
`cumberbatch-availability` query), the request after each finished local turn (two
checks in one function) and the composer's prediction atom. The cloud-task check is
left alone. The app's main process, which Superba cannot reach, would then still
refuse: it needs a ChatGPT sign-in (`getAuthStatus` with `chatgpt`/`chatgptAuthTokens`),
asks `https://chatgpt.com/backend-api/wham/predictions/config` (the app's own API
base, not `chatgpt_base_url`) and runs `thread/sample`. So the script also swaps
`appServices.cumberbatch` for a proxy, at the window's start-up call that stores the
services (`(0,m.setAppServices)(await m.appHost.services)`, the only one; up to plan
version 3 in the setter's module `GaA7`, which 26.1209 moved into the entry chunk;
26.1212 stores them in a module of their own after restricting them to what the main
process's RPC version offers, `l.setAppServices(r.M(await t.services,"public"))`,
which returns the same object). The
proxy's `requestUserMessagePrediction` asks the main process first and, when it gives
nothing, answers the composer's own request (`generationTrigger: "catch_up"`, which
only runs while the composer shows predictions and the app's setting is on) itself:
`thread/sample` through the window's app-server request client (its constructor
registers it with the script; its dispatcher is `dispatchMessage` up to 26.1204,
`transport` from 26.1209; from 26.1215 it takes more parameters after the rejection
getter, each stored as a field (`deleteCloudThread`), and registers after the last),
with the prompt chatgpt.com serves
(`speedmenu::PREDICTION_PROMPT`, `prompt_version` 5, effort `high`) plus the app's
JSON-schema instruction, one request per turn (a newer turn cancels the older one
with `thread/sample/cancel`), and returns the object the main process would (`text`,
`responseId`, `sourceTurnId`, ...). The model request goes through Codex's
`openai_base_url` like any turn, so it works with API keys and the router. The
server's `unsupported_models` and sample rates are not applied (forced: every turn).
The service swap and the client registration are patched only together.

**The durable guard** (`PatchSets::durable_guard`, GitHub PR #41) fixes a connection
loop in API-key sessions on app 26.1123.

- *The loop.* The renderer queries each host's configured languages
  (`lsp.configuredLanguageIds`) with the host connection's `revision$` in the key, so
  it asks again on every connection-state change. For the cloud host `durable`, the
  main process answers with `config/read` on that connection, which opens it. Without
  a ChatGPT token the handshake fails at once ("Sign in to ChatGPT to start a durable
  thread."). The failure schedules a reconnect, but `stopProcess` clears that timer,
  so nothing slows the next attempt. Each failure moves the state through connecting,
  error and disconnected, and the query fires again. With Settings open (the query's
  consumer), that was 289 attempts a second on Linux 26.1123.92249, more than 10 000
  in two minutes, and the window stopped answering. On macOS (the PR's report) the
  Personalization and Configuration pages stayed blank.
- *Which builds.* App 26.1123 and earlier have the loop. App 26.1201 keys the query on
  `{connected: revision}` or `{offline: disconnectCount}`, but still opens `durable`
  once at start-up. From 26.1204 the utility opens `durable` only with a durable
  token (`refreshAuthentication(getDurableToken)`), so an API-key session makes no
  attempt at all.
- *The fix.* The plan records whether the renderer still has the old query
  (`Plan::durable_languages_loop`, plan version 5). Only then does a launch patch the
  services and client hooks for the guard, whether or not the speed menu and
  predictions are on.
- *At run time.* The script puts a proxy in front of `appServices.lsp`. For host
  `durable` it first asks the local app-server for `getAuthStatus`. If the answer is
  `apikey`/`apiKey`, it returns `[]`, what the main process answers for a host it
  does not know. Any other answer, no local client or a failed check leaves the
  call to the app, and the check runs again on every call, so a hot switch is
  followed.
- *Not affected.* Other hosts and other sign-ins keep the app's own answer. A
  personal-access-token launch gets no script at all.
- *What it leaves.* No app state changes. The PR's first version called
  `remoteConnections.setAutoConnect({hostId: "durable", autoConnect: false})`, which
  disposes the host for the session and writes
  `{"durable":false}` under
  `electron-account-remote-preference:remote-connection-auto-connect-by-host-id:signed-out`
  in `.codex-global-state.sqlite`, or `.json` without the database. The app keeps
  that key per account owner, so it would also have stayed after Superba's restore.
- *What remains.* On 26.1123 the app's own one to three start-up attempts stay; they
  stop by themselves. A personal access token on 26.1123 has the same loop (about 100
  attempts a second on Linux): its sign-in gives the main process no ChatGPT token
  either. The guard does not cover it, because such a launch gets no script (the
  window is replaced once the account is confirmed). From 26.1201 the query does
  not loop with either sign-in (on 26.1209 neither makes any attempt).

**The app's language and its browser features** (`PatchSet::Language`,
`PatchSet::Features`, plan version 6) are two more sets for the same window. Both
are about the app's Statsig client (`ab.chatgpt.com`): reachable, it gives an
API-key user (`custom.auth_method = "apikey"`, anonymous) the translations layer
`72216192` = `{enable_i18n: true, locale_source: "IDE"}` and the six gates in
`plan::FEATURE_GATES` as on. Unreachable (blocked, as from mainland China), every
gate reads off with reason `NoValues` and the layer is empty, so the window stays
English whatever the app's own App language setting or the system says. Settings ›
Browser and Settings › Computer use › Google Chrome then read "Disabled by your
organization or unavailable in your region", General has no reasoning levels, and
the main process never gets the window's feature list (`setFeatures`), so none of
the bundled plugins is installed and the model has no browser use (Linux
26.1209.41427 with the host blocked through a PAC file; the in-app browser pane
itself is not gated and still opens pages).

- *Translations* (`GateKind::Language`, the messages provider, module `HHvo` in
  26.1123, 26.1209 and 26.1212). The provider reads `enable_i18n` from the layer and loads
  messages only when it is on; the locale is the app's `localeOverride` (its App
  language setting, `[desktop] localeOverride` in `config.toml`), else the IDE or
  system locale. One rule rewrites both:
  `t=(M?.get("enable_i18n",!1)||globalThis.__superbaSpeedMenu?.i18n?.()===!0)` and
  `(0,g.sd)(N=N||(globalThis.__superbaSpeedMenu?.locale?.()??N))`. The match must
  sit in the provider's own destructuring (`{children, localeOverride,
  initialMessages}` and the `{data}` of the locale query), and both reads are found
  through the layer id.
- *The client* (`GateKind::StatsigClient`, module `JPHG` in 26.1123, `L5D4` in
  26.1209, `jWtu` in 26.1212). The factory `function f(e,t,n,r){return new c.StatsigClient(e,t,n)}`
  that the provider passes to `useStatsigInternalClientFactoryAsync` is wrapped:
  `(s=>globalThis.__superbaSpeedMenu?.statsig?.(s)??s)(new c.StatsigClient(e,t,n))`.
  The language needs it (the page reads the sign-in method from the client's user),
  so the plan refuses the language without it (`NEEDS`).
- *The gates* are found by their quoted ids in any chunk (`Plan::feature_gates`,
  only the ids present are filled): browser use in the in-app browser `410262010`
  (the Browser plugin; its availability reads `statsig-disabled` without it), browser
  use's Tinysky option `1892382740`, Chrome control `410065390` (the window also
  sends `setFeatures` only once it is known, which is what installs the bundled
  plugins), Computer Use `1506311413` and the reasoning levels and persistent mode in
  Settings › General `3693343337`, and the Ultra effort `1186680773` (the app's
  multi-agent mode; its `model/list` query drops `ultra` from every model without
  it, so the levels end at Max; added in plan version 10). The script puts an
  override adapter in front of the client's own (`getGateOverride`; a `Proxy` keeps
  the app's other override methods). The app's own override answers first. A listed
  gate becomes `{value: true, reason: "Superba:Recognized"}` (the app's checks want
  a `:Recognized` reason) only while its reason is `NoValues` and its value is not
  already true, and only for a user whose `auth_method` is `apikey`/`apiKey`.
  Values the service sent, from the network or the cache, stand. Experiments and
  dynamic configs are not touched.

`Settings::app_language` (`AppLanguage`: `auto` default, `zh-CN`, `en`, `app`)
becomes `LaunchOptions::language` (`LaunchLanguage`) through
`AppLanguage::for_launch(stats_locale)`: auto with Superba in Chinese is
`Locale(zh-CN)` (as the stats line follows Superba's language), auto otherwise is
`Detect` (translations on, the app picks the language), `app` is `Unchanged` (no
patch). `Settings::app_features` (default on) becomes `LaunchOptions::features`.
`PatchSets::of_launch` takes both and gives a personal-access-token launch nothing.
The script's options carry `language: {locale}` and `features: [ids]` only when
the plan patches the module they need. The script checks the sign-in method at
every call, so a ChatGPT sign-in in the same window keeps the app's own flags and
language. Computer Use stays unavailable on Linux whatever the gate says: the
renderer reports `unsupported-platform` and the main process enables the computer
surface only on `darwin`/`win32`. The bundled plugins also need a Codex home that is
not reached through a symlink: Codex canonicalizes the marketplace path the app
passes and compares it with the uncanonical home, so a symlinked home (the e2e
harness's `/tmp/sbe2e-<n>`) refuses `openai-bundled` with or without Superba. Nothing is written into the app's settings or
state; the app's own App language row keeps working (its choice wins).

## 9. Security

- CDP binds to loopback only, uses `--remote-allow-origins=http://127.0.0.1:<port>`
  with a reserved port (Windows; with port 0 no origin is allowed at all),
  verifies the listener PID is the app main process before the first evaluate (a
  mismatch disables CDP for that session), connects only while switching, and
  evaluates only the restart call (on ChatGPT 26.1209 and later through the window's
  app services, found by importing the page's own module scripts again, which runs
  nothing) and read-only checks. The one exception is the
  speed menu (§8, "The app's speed menu with API keys"): at a launch through Superba,
  after the same owner check, it registers one document-start script in the app's
  window and stays attached without evaluating anything else. Safe mode launches without
  CDP (no hot switching, no speed menu); so does running as root.
- Keys are sent to HTTPS origins (loopback HTTP is allowed for tests). A user-created
  compatible/API-key site may persist `allow_plain_http = true` only after the user
  explicitly acknowledges that API keys and conversation contents cross the network
  unencrypted. The setting defaults to false, is inherited by router members and
  tools using that site's saved origins, and never authorizes an unrelated endpoint.
  Built-in sites and PAT retain their HTTPS requirement. Imported HTTP addresses
  remain HTTP with consent off and a prompt to confirm in provider settings; they
  cannot send keys or be switched to until confirmed. Nothing rewrites http to
  https or back: probes of an http site use http, and its WebSocket check is the
  same-scheme HTTP/1.1 Upgrade handshake on the http:// URL (what a `ws://` URL
  means on the wire); redirects are never followed. An unconfirmed non-loopback
  http line gets no request at all, not even an unauthenticated probe
  (`Http::send` refuses it before any network I/O). Plain-http requests (probes
  and router forwarding) always connect directly, never through the system or
  environment proxy, so the clear-text hop is only between this machine and the
  confirmed host. A restore applies consent only when exactly one site owns the
  restored origin, so one site's consent never covers another site's key.
  Saving a site without the consent its plain-http lines need (consent
  withdrawn, or a re-import, which never imports consent) first takes its
  providers out of the router and only then saves the site. Whether the router
  routes them is asked of the running router (its admin status), so providers
  only Claude Code or a tool routes count too; the stored configuration counts
  only when no router process can be running. The rewrite must be loaded by the
  running router (`RouterManager::rewrite_enforced` reloads whatever one health
  check says): when a router may be running (service, process or port alive)
  but does not load it, the previous files are put back and nothing is saved.
  After the rewrite the running router is asked again and must no longer send
  the site's key to its plain-http origins; with an unreadable router
  configuration or keys only a router that is not running is accepted.
  Consent is given only in the app's provider forms: `spb site add/edit` refuses
  non-loopback HTTP (its error shows only scheme, host and port).
- Keys are never logged, never placed on command lines (remote writes use stdin),
  and are stored in the keyring.
- `auth.json` is written 0600; stashes and backups of logins are encrypted
  (ChaCha20-Poly1305, key in the keyring).
- Superba refuses to run under `sudo` (euid 0 with `SUDO_USER`) and, on Windows, as
  another account than the user signed in at this computer (SYSTEM and the other
  service accounts, another user through `runas` or a scheduled task; the token's
  user SID compared with the SID of the user of the process's session, or of the
  active console session from session 0: `superba_switch::privilege`): switching,
  "Open ChatGPT", recovery and every `SwitchService` method that writes its files
  (`Switcher::refuse_elevated`); the GUI does not start at all as another account
  and says why in a message box (on the console user's desktop from session 0).
  An elevated token of the signed-in user is allowed (same account and profile;
  with UAC off every process is elevated); the GUI says so once. A
  real root user is
  allowed but never gets a debugging port (any local user could drive a root-owned
  Codex through it).
- Repository hygiene: no secrets, certificates, internal hosts or relay internals in
  tracked files; private material lives in the git-ignored `.secrets/` and
  `.private/` directories and is read at run time through environment variables.

## 10. Codex settings catalog

`superba-catalog` (library) and `superba-catalog-gen` (maintainer tool, never
linked into `superba` or `spb`) describe which `config.toml` keys and `[features]`
each Codex release understands. Sources per `openai/codex` release tag:
`codex-rs/core/config.schema.json`, the `FEATURES` registry in
`codex-rs/features/src/lib.rs` and the aliases in `codex-rs/features/src/legacy.rs`.

| Layer | Path | Owner |
|---|---|---|
| Per-version catalogs (upstream data only) | `catalog/dist/codex-<version>.json`, `dist/changes/*.md` | generator |
| SHA-256 manifest with a serial, ed25519 signature | `catalog/dist/index.json`, `index.json.sig` | generator / maintainer |
| Categories, platform hints, the "Common" list (Superba's own settings included) | `catalog/curation.toml` | people |
| Official English (copied) + Chinese (people only) | `catalog/overlay/*.toml` | generator + people |
| Included releases | `catalog/sources.toml` | people |

- The tree is compiled in (`build.rs` packs it, zstd) and verified against the index
  at load. `CatalogStore::for_version` returns the exact version, else the nearest
  older one with a notice, or the latest with a "newer than the catalog" warning.
  Lookups never use `CodexVersion::meets`: the app bundles alphas that differ from
  their release (`0.162.0-alpha.17.2` is included explicitly).
- Explanations: `en` is upstream text only (schema descriptions, enum value docs,
  experimental menu text); missing text stays empty and is flagged. Chinese is
  written by people; `en_hash` / `zh_basis` mark stale translations. Rust doc
  comments are kept in `dist/` for reviewers and are not shown as explanations.
- Runtime cross-check: `parse_features_list` + `cross_check` compare
  `codex features list` of each target with its catalog version.
- Remote updates (`remote::refresh`) are off by default; when enabled they need a
  valid signature from `integrity::TRUSTED_KEYS` and a serial not below the one in
  use, and fall back to the built-in snapshot on any failure.
- `.github/workflows/catalog-update.yml` polls upstream tags every 6 hours and opens
  a pull request; the contributor guide is `catalog/CONTRIBUTING.md`.

## 11. GUI shell

`superba-gui` draws a sidebar (Overview; Connect: Providers / Models / Router /
Usage; Codex: Settings / Prompts / Sessions / Remote hosts / Updates; Superba: Diagnostics /
Preferences at the bottom) and the page, in a window without a title bar. There is
no demo mode; tests use an in-memory `SwitchService` under
`crates/superba-gui/tests/support`.

- **Window frame** (`chrome/`, geometry in `design::tokens::chrome`): pages sit
  in a content card floating on the window background; the empty top of the
  window moves it (`ViewportCommand::StartDrag`, the system's move loop). macOS:
  full-size content view under a transparent title bar, native traffic lights.
  Windows: winit's decorated window with a comctl32 subclass that takes the
  caption into the client area (`WM_NCCALCSIZE`), keeps the native resize
  borders and answers `HTMAXBUTTON` over Superba's maximize button (Snap
  Layouts); Superba draws the caption buttons. Linux: undecorated, round window
  buttons and resize edges that hand off to the window manager
  (`ViewportCommand::BeginResize`). Window buttons are AccessKit buttons named
  "Minimize / Maximize / Restore / Close window", outside the Tab order.

- **Page modules.** Pages with their own state (`pages::providers`, `models`,
  `router`, `settings`, `prompts`, `sessions`, `hosts`, `updates`) expose `State`,
  `show(ui, cx, state, out)`, `palette(cx, state)` and
  `command(state, cx, cmd, out)`; they return `Action`s and run background reads
  with `runtime::task` and `Cx::service`. The contract is documented in
  `pages/mod.rs`. Router (settings only: on/off, members and failover order,
  stickiness, prices, stats line, recording) and Usage (最近请求 / 活动请求 / 统计)
  share `pages::router::State`: `show` / `show_usage`, `command` /
  `usage_command`.
- **Command palette** (`palette.rs`, Cmd/Ctrl+K): entries from the shell (switch
  line or profile, restore, go to a page, test lines, open/restart the app) plus
  each page module's `palette()`; `Action::PageCommand` routes a choice back to
  its page.
- **Switching UI.** The plan states of 4. are a floating overlay at the bottom of
  the window (countdown hairline, Enter / Esc); it never moves the page. Line
  tiles, the Connection page and the palette show what Automatic authentication
  resolves to per line (`connection::decision_with`) but send no auth mode: the
  planner decides, and the overlay shows its fallback reason and the settings
  diff (`SwitchService::plan_settings`).
- **Account and usage.** The overview's account section calls
  `SwitchService::account` (identity from whoami, balance / plan / expiry from the
  standard billing endpoints) after each overview that changes the applied
  profile; the Usage page asks for a `UsageQuery` only when it opens without data
  for its range or on refresh (Krill rate-limits those endpoints; `superba-net`
  caches them on disk).
- **Tray and window life** (`tray/`, item 70). `tray::menu` builds the menu as
  data from `Data` (Open Superba, the provider and line in use with a switch
  submenu, ChatGPT through Superba, the router, Quit); the platform icon renders
  it: tray-icon + muda on Windows (`Shell_NotifyIcon`) and macOS (`NSStatusItem`,
  template image; the app leaves the Dock while hidden), ksni on Linux (a
  StatusNotifierItem over D-Bus, no GTK; no `org.kde.StatusNotifierWatcher` = no
  tray). Icon and menu events reach the app through a queue plus a repaint
  request, so a hidden window (eframe runs `App::logic` for it) handles them.
  `tray::close::WindowLife` decides what a close request does (hide, ask once,
  quit) from `Settings::close_action`; Quit from the tray or the palette always
  quits. A native Wayland window cannot hide: Superba opens through XWayland when
  it keeps running in the tray, or restarts itself with `--start-in-tray`. One
  window per user: a second start sends `show` over `instance.rs`
  (`superba-gui/1`, shared with `--launch-chatgpt`).
- **Fonts.** Geist Sans is bundled with tabular figures mapped as the default
  digits (`tools/freeze-tnum.py`), so numbers align without OpenType features.
- **Screenshots.** `tools/screenshots/shoot.py` runs the real `superba` / `spb`
  under Xvfb with an isolated `HOME`, a throwaway CA and `mockrelay.py` (three
  https lines serving whoami, accounts/check, models, billing, organization usage
  and costs, responses), optionally with the real desktop app for the countdown
  overlay, and writes `docs/screenshots/<page>-<theme>-<lang>.png`. Superba lists
  every desktop app of the user, so on Linux the script runs itself in an
  unprivileged user + PID namespace (same uid) and refuses to shoot while an app
  of another HOME is visible.

### Background probing (user request 34)

Nothing on a timer starts a process, and nothing runs while the window is hidden
except the router watchdog, the notification watcher and, only while ChatGPT
accounts are saved, their limits reads (one short Codex helper per account and
minute, section 8 "Saved ChatGPT accounts").

- **Environment monitor** (`superba_switch::monitor::EnvMonitor`, one thread
  `superba-env-monitor` per `Switcher`, started by the GUI's first
  `SwitchService::environment_event(Shown)`). It owns the slow facts: desktop app
  installs (paths, versions, MSIX packages) and Codex binaries (bundled and CLI,
  with versions). The overview, Updates, Models and Settings views read its
  snapshot (`Arc` clone); `plan`, `execute`, `recover` and installs still detect
  themselves. It detects again on: an explicit refresh (`EnvironmentEvent::Refresh`:
  Refresh, "Check now"; cached probes are forgotten, so each binary is asked once);
  an action (`invalidate` after `execute`, `install_codex`, `rollback_codex`,
  `versions(true)`); a change seen by the stamp check every 30 s while shown
  (`AppController::environment_stamp`: size and mtime of the install locations and
  the directories installs are discovered in, the PATH directories, the standalone
  Codex layout in the Codex home (`packages/standalone`, its `current` link), the
  binaries found and their launchers' targets, on Windows the MSIX repository
  registry key's last write time; metadata only, no directory listing; the Codex
  home's own files are read by the overview directly); the focus coming back
  (a check, a detection when the last one is over 10 min old); and every 30 min
  while shown. Hidden: no checks; a pending detection waits for the next read.
  `spb` and tests run no thread: the first read detects, events and `invalidate`
  make the next read detect again.
- **Probe caches** (`superba-appctl`): `codex --version` answers (also "none") are
  kept per binary file and launcher target stamp until an explicit refresh
  (`AppController::forget_cached_probes`); the Windows PowerShell package fallback
  (only without a readable registry) runs once until then; CDP listener checks
  (`lsof` on macOS) are kept for the life of the app process (pid + start time),
  negative answers re-checked three times with growing pauses.
- **Fast facts** keep cheap probes: the overview reads the process table once
  (`AppController::session_and_processes`), `config.toml` / `auth.json`, the
  bridge (CDP on loopback) and the account summary (cached 60 s by `superba-net`).
  The Router page's service status (`systemctl`, `launchctl print`, `tasklist`) is
  remembered by `RouterManager::overview` until a lifecycle call or a liveness
  change; liveness itself is HTTP on loopback. WSL distributions come from the
  registry (cached 30 s, read again on an explicit refresh); which of them run is
  asked (`wsl.exe --list --running`) only by a switch plan and `spb wsl list`,
  and nothing on a timer runs a script inside a distribution.
- **GUI cadence** (`superba_gui::cadence`): overview every 5 s while shown (an
  unchanged answer does not wake the window), router watchdog every 5 s also
  while hidden (eframe calls only `App::logic` then), remote host list every
  5 min and when the focus comes back after a minute, Superba's update check once
  a day while shown; window shown / hidden / focus events go to the monitor, and a
  new `environment_generation` reloads the views built from it.

## 12. Packaging and self-update

`superba`, `spb` and `superba-router` ship together in every release archive
(`.github/workflows/release.yml`, `scripts/release/`): next to each other in the
Linux tarballs and the Windows zip, `superba-router` inside
`Superba.app/Contents/MacOS` on macOS (with `spb` beside the bundle), and `spb` +
`superba-router` in the headless static musl archive. CI builds `spb` and
`superba-router` without GUI packages. Details: `scripts/release/README.md`.

### Self-update (`superba_versions::selfupdate`)

- **Check.** `SelfUpdater::check` follows the update channel (`UpdateChannel`:
  `Settings::update_channel`, else Preview on a pre-release build and Stable
  otherwise). Stable asks `<api>/releases/latest`; Preview asks
  `<api>/releases?per_page=30` and takes the newest release and the newest final
  release of that page by `semver` precedence (`release::parse_list`; drafts and
  tags the release workflow would not make are ignored), plus
  `releases/latest` only when the page holds no final release. Each answer is
  conditional on its stored ETag (both caches survive a channel switch), with an
  8 s deadline and no credentials, through the shared `http::client`. 404 / 401 /
  403 are `PageUnavailable` (the repository is private), network errors and 5xx
  are `CheckFailed`; neither is retried before 24 h / 1 h. A rate-limited answer
  (403 with `x-ratelimit-remaining: 0`, or 429) stores `x-ratelimit-reset` /
  `Retry-After` (at most an hour) as `limited_until`: no request goes out before
  it, also not for a manual check, and the cached answer stays. The cached answer
  is compared with `CARGO_PKG_VERSION` on every read (`semver` precedence: a
  pre-release is older than its release), so a finished update never shows itself
  as available and an older release is never offered. `SelfUpdater::install_version`
  installs a release the user named (`releases/tags/<tag>`), also an older one,
  except on Windows (the MSI only upgrades). The link to the release page is built
  from the tag, never taken from the API.
- **Assets** (`release::asset_name`): macOS `superba-<v>-macos-universal.zip`,
  Windows `superba-<v>-windows-x86_64.msi`, Linux `superba-<v>-linux-{x86_64,aarch64}.tar.gz`,
  the static build `spb-<v>-linux-x86_64-musl.tar.gz`. An asset counts only when the
  release lists it together with `SHA256SUMS.txt`.
- **Install** (`SelfUpdater::install`): download from
  `<downloads>/<tag>/<asset>` (override > GitHub; third-party proxies only when
  enabled and never for `SHA256SUMS.txt`), resumable, size from the release listing
  and SHA-256 from the same release's `SHA256SUMS.txt` verified **before**
  extraction (`http::download`), extraction with `extract::extract` (tar.gz) or
  `selfupdate::zipx` (macOS zip: no links, no traversal, `\` is a separator, CRC and
  size checked; the Windows MSI is not unpacked), a smoke test of the new `spb --version`, then the swap
  (`selfupdate::apply`): copies next to the targets, rename over them with the old
  file kept until all swaps worked (all or nothing); macOS renames the bundle
  aside as `.Superba.app.previous` (removed by the next start that runs the new
  version) and replaces the `spb` beside it; Windows downloads and verifies the
  MSI and hands it over (`SelfUpdater::windows_msi_handoff`): a copy of
  `superba.exe` outside the install folder runs `superba.exe --finish-update
  --wait-pid N --msi M ...` (`selfupdate::finish`), which waits for the old
  process, runs `msiexec /i M /passive` (per-user install, fixed UpgradeCode),
  runs `spb self-update restart-router` and starts the new Superba. If the
  location is not writable the verified package is kept and
  `SelfInstallOutcome::Manual` carries short steps.
- **Log and record.** Every attempt is logged step by step, with times, in
  `<data>/logs/selfupdate.log` (`selfupdate::runlog`; the four attempts before are
  kept as `selfupdate.1.log` ...): the download source and checksum, the swap or
  the hand-off, and the second stage (`finish::run_with`: waiting for the old
  process and its timeout, the `msiexec` command line and its exit code with the
  meaning, a verbose `selfupdate-msiexec.log`, the router restart and its output,
  the relaunch). `selfupdate.json` records the attempt (`selfupdate::record`:
  running, installed, handed off, done, manual, failed, with the reason); the
  second stage finishes it before it starts the new version. The next start turns
  a failed attempt, a problem after the install (router restart, a pending Windows
  restart), an attempt that never finished, or a "success" that left the old
  version running into `SelfUpdateView::problem`: a sticky toast once
  (`SwitchService::self_update_acknowledge`), a callout on the Updates page until
  the next attempt, and a line in `spb self-update check`.
- **Wiring.** `SwitchService::self_update_{view,check,skip,install}` and
  `self_update_restart_router` (defaults: not implemented) are implemented by
  `superba-switch` (`selfupdate.rs`), which adds Preferences (`Settings::
  auto_update_check`, `update_channel`), the network settings and the router
  (`RouterControl::restart`, only when the service is installed and running).
  `spb self-update check|install` and the GUI call only the service; `superba
  --finish-update` is handled in `main.rs` before any other argument parsing.
- **Overrides** (tests): `SUPERBA_SELF_UPDATE_API`, `SUPERBA_SELF_UPDATE_DOWNLOADS`,
  https or loopback only (`sources::override_base`).

## 13. Notifications (GH#12)

```
Codex notify / lifecycle hook ─┐                                  ┌─ Telegram, Feishu, WeCom,
Claude Code hooks ─────────────┼─ spb notify codex|hook ─┐        │  DingTalk, ServerChan,
rollout watcher (GUI, 20 s) ───┤                         ├─ SwitchService::notify_* ─ Notifier ─┤  PushPlus, Bark, ntfy,
switch / update (service) ─────┤                         │        │  webhook
router outage (spb notify event, from superba-router) ───┘        └─ <data>/notify/{state,log}
```

- **Entry points.** Codex runs `notify = [spb, "notify", "codex", ("--", <the
  user's program>...)]` after each finished turn (it does not wait; the JSON is
  the last argument; a turn that ends with an error runs nothing, so failures
  come from the rollout watcher). Codex's and Claude Code's lifecycle hooks run
  `spb notify hook <harness>` with JSON on stdin. Hook entry points never write
  to stdout (harnesses read it as the hook's answer) and always exit 0.
- **Preferences** live in `Settings::notify` (`profiles.json`, no secret). A
  channel's secret fields are one JSON object in the key store under the entry
  `notify-<channel id>` (`SecretStore::put`), shown only as masked hints.
- **Policy** (`superba_notify::policy`) runs under `<data>/notify/state.lock`
  because hooks are separate processes: master switch, triggers, muted
  harnesses, minimum task length, quiet hours (local time from
  `localtime::offset_secs`), dedupe by turn id (an update by version), a
  per-channel per-minute limit whose dropped count goes into the next message.
- **Enrichment** reads the Codex rollout of the turn (duration, tokens as the
  difference of `total_token_usage`, model; waiting up to 1.5 s for the
  `task_complete` line) or the Claude Code transcript, the session title
  (`superba_sessions::titles`) and the cost from the price table.
- **Sending**: one request per channel, concurrently, 10 s timeout, no redirects,
  https or loopback http; answers with an error code in a 200 body count as
  failures; errors lose URLs and every secret value before they are shown or
  logged. The log holds event kind, harness, channel id and outcome only.
- **Codex hooks in `config.toml`** go through the file editor's save (state lock,
  compare-and-swap, encrypted backup). Trust for the `PermissionRequest` hook is
  recorded only on the user's request, with the hash Codex reports in
  `hooks/list` over `codex app-server` (Superba never computes it).

## 14. Coding-agent tools (`superba-tools`)

`SwitchService::tools` / `tool_run` / `tool_settings` (the Updates page's
"Coding-agent tools" section, `spb tools`) are implemented by `superba-switch`
with `superba_tools::ToolManager`, built per call from the local context and
the network settings; its `ToolHost` checks Windows installer signatures through
`AppController::verify_package_signature`.

- **Descriptors** (`descriptor.rs`): per tool and OS the support level (full,
  install-only, link, unavailable), the method, the source of the newest
  version, the channels, the command, the tool's own updater and how Superba
  turns it off. The tool modules (`tools/*.rs`) carry them out; the research
  reports (`multi-harness.md` §5) are their source.
- **Detection** reads files first (launcher links, `package.json`, `Uninstall`
  registry entries, Info.plist) and runs `--version` only when it must (cached
  per file size and mtime); an install's kind decides who updates it: Superba's
  method, or the tool's own package manager (npm with the prefix the install
  lives in, Homebrew, WinGet, `pi update`); system-wide installs only show their
  command.
- **Operations** take a per-tool lock (`<data>/tools/<tool>.lock`), log each
  step (`<data>/logs/tools/<tool>.log`, four previous kept), download through
  `.part` files with resume and verify before use (`http::download`: sha256 /
  sha512 / size; signature for Windows installers), extract with the archive
  rules (no links, no traversal, bounded), run commands with stdin closed, a
  deadline and a cancel that ends the process tree, and record what Superba
  created (`<data>/tools/state.json`: install, launchers in `~/.local/bin`,
  user `PATH` entries on Windows, the updater switch with the value it
  replaced) so a removal takes back exactly that. `latest.json` caches the
  newest version per channel for a day.
- **Never**: administrator rights, a change to a tool's settings or data on
  install / update / removal (the updater switch is a separate, explicit
  change of one key), shell start-up files.
- WSL distributions are not covered yet (TODO: run the Linux flows inside a
  distribution through `superba-remote`'s WSL plumbing).
