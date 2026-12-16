//! Model catalog behaviour on a computer that has only the Codex CLI (no
//! ChatGPT desktop app installed): the terminal Codex (`terminal_cli`) is the
//! catalog's consumer, `AppSpeedMenu` alone writes no file and gives no
//! warning, the start-up check tracks CLI upgrades, and `ModelsView` agrees.

#![allow(missing_docs)]

mod fakes;

use std::path::PathBuf;
use std::sync::Arc;

use fakes::v3::files_in;
use fakes::*;
use pretty_assertions::assert_eq;
use superba_core::{
    ActiveState, AppInstall, AppVariant, AuthMode, BlockReason, CatalogFileStatus, CatalogMode,
    CodexBinary, CodexVersion, Error, ExecuteOptions, InstallSource, Locale, ModelListSource,
    ModelOverride, ModelPicker, ModelsViewRequest, NoEvents, OutcomeStatus, PersistentLimit,
    ProfileId, RestartKind, RouterInstallRequest, SafeDefaults, SiteId, SpeedTier, SwitchIntent,
    SwitchOutcome, SwitchPlan, SwitchRequest, SwitchService, Timestamp,
};
use superba_switch::{Switcher, messages};

fn req(profile: &str) -> SwitchRequest {
    SwitchRequest::profile(ProfileId::new(profile))
}

fn router_on_request() -> SwitchRequest {
    let mut r = SwitchRequest::profile(ProfileId::new(""));
    r.intent = SwitchIntent::Router { enable: true };
    r
}

fn set_profile(w: &World, f: impl FnOnce(&mut superba_core::Profile)) {
    let mut set = w.profiles.set.lock().unwrap();
    let p = set
        .profiles
        .iter_mut()
        .find(|p| p.id.as_str() == "work")
        .unwrap();
    p.auth_mode = AuthMode::ApiKey;
    f(p);
}

fn window(n: u64) -> ModelOverride {
    ModelOverride {
        context_window: Some(n),
        ..ModelOverride::default()
    }
}

fn desired(plan: &SwitchPlan) -> &superba_core::ResolvedProfile {
    plan.config
        .as_ref()
        .and_then(|c| c.desired.as_ref())
        .expect("config plan")
}

fn keys(notices: &[superba_core::Notice]) -> Vec<String> {
    notices.iter().map(|n| n.text.key.clone()).collect()
}

fn catalog_block(plan: &SwitchPlan) -> superba_core::LocalizedText {
    match &plan.primary {
        RestartKind::Blocked { reasons } => reasons
            .iter()
            .find_map(|r| match r {
                BlockReason::ModelCatalog { reason } => Some(reason.clone()),
                _ => None,
            })
            .expect("a model catalog block"),
        other => panic!("{other:?}"),
    }
}

/// Remove the desktop app install and running session, leaving a terminal
/// Codex binary with `version` at `path` and `path_rank`.
fn cli_only(w: &World, path: &str, version: Option<&str>, path_rank: Option<usize>) {
    w.app.installs.lock().unwrap().clear();
    w.set_session(None);
    *w.app.binaries.lock().unwrap() = vec![CodexBinary {
        path: PathBuf::from(path),
        version: version.map(|v| CodexVersion::parse(v).unwrap()),
        source: InstallSource::Npm,
        path_rank,
    }];
}

async fn execute(sw: &Switcher, plan: SwitchPlan) -> SwitchOutcome {
    sw.execute(
        plan,
        ExecuteOptions {
            allow_full_restart: true,
            turn_quiet_ms: 0,
            ..ExecuteOptions::default()
        },
        Arc::new(SafeDefaults),
        Arc::new(NoEvents),
    )
    .await
    .unwrap()
}

fn applies(w: &World) -> usize {
    w.calls()
        .iter()
        .filter(|c| c.starts_with("config.apply"))
        .count()
}

/// Apply `work` on a CLI-only machine with a per-model context window so a
/// catalog file exists on disk and `config.toml` names it.
async fn applied_cli_with_catalog(w: &World, sw: &Switcher) -> PathBuf {
    set_profile(w, |p| {
        p.model_overrides
            .insert("gpt-6-astra".into(), window(400_000));
    });
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    let file = desired(&plan).model_catalog.clone().expect("catalog file");
    let outcome = execute(sw, plan).await;
    assert_eq!(outcome.status, OutcomeStatus::Switched, "{outcome:?}");
    assert!(file.exists(), "catalog file written");
    w.config.state.lock().unwrap().active = Some(ActiveState {
        profile_id: Some(ProfileId::new("work")),
        site_id: Some(SiteId::new("krill")),
        line_id: None,
        auth_mode: Some(AuthMode::ApiKey),
        generation: 1,
        applied_at: Timestamp(T0),
    });
    std::fs::write(
        w.ctx.codex_home().config_toml(),
        format!("model_catalog_json = {:?}\n", file.display().to_string()),
    )
    .unwrap();
    file
}

// ---------------------------------------------------------------------------
// Direct switches with CLI-only consumers
// ---------------------------------------------------------------------------

#[tokio::test]
async fn cli_only_override_picker_and_ultrafast_plan_and_execute_for_cli_version() {
    // 1. Per-model override on a Krill profile.
    let w = World::new();
    cli_only(&w, "/usr/local/bin/codex", Some("0.177.1"), Some(0));
    set_profile(&w, |p| {
        p.model_overrides
            .insert("gpt-6-astra".into(), window(400_000));
    });
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    let path = desired(&plan).model_catalog.clone().expect("catalog file");
    let call = w.v3.builder.calls.lock().unwrap().last().unwrap().clone();
    assert_eq!(call.consumer, CodexVersion::new(0, 177, 1));
    assert_eq!(
        *w.app.preflights.lock().unwrap(),
        vec![PathBuf::from("/usr/local/bin/codex")]
    );
    let outcome = execute(&sw, plan).await;
    assert_eq!(outcome.status, OutcomeStatus::Switched, "{outcome:?}");
    assert!(path.exists());

    // 2. Provider picker on a compatible site.
    let w = World::new();
    cli_only(&w, "/usr/local/bin/codex", Some("0.177.1"), Some(0));
    let base = url::Url::parse("https://api.example.test/v1").unwrap();
    let compat =
        superba_switch::new_compatible_site(SiteId::new("my-site"), "My site", &base).unwrap();
    w.profiles.set.lock().unwrap().custom_sites.push(compat);
    set_profile(&w, |p| {
        p.site_id = SiteId::new("my-site");
        p.line_id = None;
        p.model_picker = ModelPicker::Provider;
    });
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    let path = desired(&plan).model_catalog.clone().expect("catalog file");
    let call = w.v3.builder.calls.lock().unwrap().last().unwrap().clone();
    assert_eq!(call.consumer, CodexVersion::new(0, 177, 1));
    assert_eq!(
        *w.app.preflights.lock().unwrap(),
        vec![PathBuf::from("/usr/local/bin/codex")]
    );
    let outcome = execute(&sw, plan).await;
    assert_eq!(outcome.status, OutcomeStatus::Switched, "{outcome:?}");
    assert!(path.exists());

    // 3. Ultrafast speed tier.
    let w = World::new();
    cli_only(&w, "/usr/local/bin/codex", Some("0.177.1"), Some(0));
    set_profile(&w, |p| {
        p.model.speed = Some(SpeedTier::Ultrafast);
    });
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    let path = desired(&plan).model_catalog.clone().expect("catalog file");
    let call = w.v3.builder.calls.lock().unwrap().last().unwrap().clone();
    assert_eq!(call.consumer, CodexVersion::new(0, 177, 1));
    assert_eq!(call.speed, SpeedTier::Ultrafast);
    assert_eq!(desired(&plan).model.speed, Some(SpeedTier::Ultrafast));
    let outcome = execute(&sw, plan).await;
    assert_eq!(outcome.status, OutcomeStatus::Switched, "{outcome:?}");
    assert!(path.exists());
}

#[tokio::test]
async fn cli_only_finds_codex_at_path_rank_3_and_off_path_non_app_copy() {
    // 1. Codex in the 4th PATH directory (path_rank = Some(3)) is chosen.
    let w = World::new();
    cli_only(&w, "/opt/node/bin/codex", Some("0.177.1"), Some(3));
    set_profile(&w, |p| {
        p.model_overrides
            .insert("gpt-6-astra".into(), window(400_000));
    });
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    let path = desired(&plan).model_catalog.clone().expect("catalog file");
    let call = w.v3.builder.calls.lock().unwrap().last().unwrap().clone();
    assert_eq!(call.consumer, CodexVersion::new(0, 177, 1));
    assert_eq!(
        *w.app.preflights.lock().unwrap(),
        vec![PathBuf::from("/opt/node/bin/codex")]
    );
    let outcome = execute(&sw, plan).await;
    assert_eq!(outcome.status, OutcomeStatus::Switched, "{outcome:?}");
    assert!(path.exists());

    // 2. Codex not on PATH (path_rank = None, not an app copy), even alongside
    // an unranked app copy that terminal_cli skips.
    let w = World::new();
    w.app.installs.lock().unwrap().clear();
    w.set_session(None);
    *w.app.binaries.lock().unwrap() = vec![
        CodexBinary {
            path: PathBuf::from("/leftover/app/resources/codex"),
            version: Some(CodexVersion::new(0, 160, 0)),
            source: InstallSource::AppBundled,
            path_rank: None,
        },
        CodexBinary {
            path: PathBuf::from("/home/u/.cargo/bin/codex"),
            version: Some(CodexVersion::new(0, 177, 4)),
            source: InstallSource::Cargo,
            path_rank: None,
        },
    ];
    set_profile(&w, |p| {
        p.model_overrides
            .insert("gpt-6-astra".into(), window(400_000));
    });
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    let call = w.v3.builder.calls.lock().unwrap().last().unwrap().clone();
    assert_eq!(call.consumer, CodexVersion::new(0, 177, 4));
    assert_eq!(
        *w.app.preflights.lock().unwrap(),
        vec![PathBuf::from("/home/u/.cargo/bin/codex")]
    );
}

#[tokio::test]
async fn neither_app_nor_usable_codex_fails_with_no_app() {
    // 1. Neither app nor any codex binary.
    let w = World::new();
    w.app.installs.lock().unwrap().clear();
    w.set_session(None);
    w.app.binaries.lock().unwrap().clear();
    set_profile(&w, |p| {
        p.model_overrides
            .insert("gpt-6-astra".into(), window(400_000));
    });
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    let reason = catalog_block(&plan);
    assert_eq!(reason.key, "switch.models.no_app");
    let en = messages::catalog(Locale::En).text(&reason);
    let zh = messages::catalog(Locale::ZhCn).text(&reason);
    assert!(en.contains("ChatGPT app location"), "{en}");
    assert!(en.contains("codex"), "{en}");
    assert!(zh.contains("codex"), "{zh}");

    // 2. A terminal CLI without a known version is not usable.
    let w = World::new();
    cli_only(&w, "/usr/local/bin/codex", None, Some(0));
    set_profile(&w, |p| {
        p.model_overrides
            .insert("gpt-6-astra".into(), window(400_000));
    });
    let plan = w.switcher().plan(req("work")).await.unwrap();
    assert_eq!(catalog_block(&plan).key, "switch.models.no_app");

    // 3. Only an app copy (not on PATH) is not a terminal CLI.
    let w = World::new();
    w.app.installs.lock().unwrap().clear();
    w.set_session(None);
    *w.app.binaries.lock().unwrap() = vec![CodexBinary {
        path: PathBuf::from("/leftover/app/resources/codex"),
        version: Some(CodexVersion::new(0, 177, 1)),
        source: InstallSource::AppBundled,
        path_rank: None,
    }];
    set_profile(&w, |p| {
        p.model_overrides
            .insert("gpt-6-astra".into(), window(400_000));
    });
    let plan = w.switcher().plan(req("work")).await.unwrap();
    assert_eq!(catalog_block(&plan).key, "switch.models.no_app");
}

#[tokio::test]
async fn app_without_bundled_codex_plus_a_cli_still_fails_with_no_consumer() {
    let w = World::new();
    {
        let mut installs = w.app.installs.lock().unwrap();
        installs[0].bundled_codex = None;
        installs[0].bundled_codex_version = None;
    }
    // A usable terminal CLI is present, but the detected app must not fall
    // back to it (Windows extracts its Codex later; user bug 143).
    *w.app.binaries.lock().unwrap() = vec![CodexBinary {
        path: PathBuf::from("/usr/local/bin/codex"),
        version: Some(CodexVersion::new(0, 177, 1)),
        source: InstallSource::Npm,
        path_rank: Some(0),
    }];
    set_profile(&w, |p| {
        p.model_overrides
            .insert("gpt-6-astra".into(), window(400_000));
    });
    let plan = w.switcher().plan(req("work")).await.unwrap();
    assert_eq!(catalog_block(&plan).key, "switch.models.no_consumer");
}

#[tokio::test]
async fn cli_refusing_the_built_file_blocks_with_preflight_failed() {
    let w = World::new();
    let cli_path = "/opt/codex/bin/codex";
    cli_only(&w, cli_path, Some("0.177.1"), Some(3));
    w.app
        .refusing_binaries
        .lock()
        .unwrap()
        .push(PathBuf::from(cli_path));
    set_profile(&w, |p| {
        p.model_overrides
            .insert("gpt-6-astra".into(), window(400_000));
    });
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    let reason = catalog_block(&plan);
    assert_eq!(reason.key, "switch.models.preflight_failed");
    assert!(
        reason.render_fallback().contains(cli_path),
        "{}",
        reason.render_fallback()
    );
    assert!(plan.config.is_none());
    assert!(files_in(&w.ctx.codex_home().superba_dir()).is_empty());
}

// ---------------------------------------------------------------------------
// AppSpeedMenu, tier-suffix guard, MixedModels, PersistentBudget
// ---------------------------------------------------------------------------

#[tokio::test]
async fn cli_only_speed_menu_alone_writes_no_file_and_warns_nothing_direct_and_routed() {
    // 1. Direct switch on Krill with default app_speed_menu = true.
    let w = World::new();
    cli_only(&w, "/usr/local/bin/codex", Some("0.177.1"), Some(3));
    w.profiles.set.lock().unwrap().settings.app_speed_menu = true;
    set_profile(&w, |_| {});
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    assert_eq!(desired(&plan).model_catalog, None);
    assert!(w.v3.builder.calls.lock().unwrap().is_empty());
    assert!(w.app.preflights.lock().unwrap().is_empty());
    assert!(
        !keys(&plan.warnings).contains(&"switch.models.menu_catalog_later".to_owned()),
        "{:?}",
        keys(&plan.warnings)
    );

    // 2. Routed switch with default app_speed_menu = true.
    sw.router_install(RouterInstallRequest {
        members: vec![ProfileId::new("work")],
    })
    .await
    .unwrap();
    let plan = sw.plan(router_on_request()).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    assert_eq!(desired(&plan).model_catalog, None);
    assert!(w.v3.builder.calls.lock().unwrap().is_empty());
    assert!(
        !keys(&plan.warnings).contains(&"switch.models.menu_catalog_later".to_owned()),
        "{:?}",
        keys(&plan.warnings)
    );
}

#[tokio::test]
async fn cli_only_with_app_menu_on_does_not_turn_on_tier_suffix_names() {
    let w = World::new();
    cli_only(&w, "/usr/local/bin/codex", Some("0.177.1"), Some(0));
    let mut sites = superba_core::catalog::builtin_sites();
    let mut krill = sites.remove(0);
    krill.id = SiteId::new("suffix-cli-test");
    krill.capabilities.tier_model_suffix = true;
    let path = w.tmp.path().join("sites.json");
    std::fs::write(&path, serde_json::to_vec(&vec![krill]).unwrap()).unwrap();
    w.profiles.set.lock().unwrap().settings.app_speed_menu = true;
    set_profile(&w, |p| {
        p.site_id = SiteId::new("suffix-cli-test");
        p.line_id = None;
        p.model.model = Some("gpt-6-astra".into());
        p.model.speed = Some(SpeedTier::Fast);
    });
    let mut deps = w.deps();
    deps.ctx = superba_core::LocalContext::new(
        w.ctx.home_dir.clone(),
        w.ctx.data_dir.clone(),
        Arc::new(
            superba_core::MapEnv::new()
                .with(superba_switch::ENV_SUPERBA_TEST_SITES, path.as_os_str()),
        ),
    );
    let sw = Switcher::with_tuning(deps, w.switcher().tuning().clone());
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    let d = desired(&plan);
    assert_eq!(d.model.model.as_deref(), Some("gpt-6-astra"));
    assert_eq!(d.model.speed, Some(SpeedTier::Fast));
    assert_eq!(d.model_catalog, None);
}

#[tokio::test]
async fn cli_only_mixed_models_and_persistent_budget_write_a_catalog_file() {
    // 1. Mixed models (direct and routed) build a catalog file with the CLI.
    let w = World::new();
    cli_only(&w, "/usr/local/bin/codex", Some("0.177.1"), Some(3));
    {
        let mut set = w.profiles.set.lock().unwrap();
        set.settings.app_speed_menu = true;
        set.settings.router.catalog.mode = CatalogMode::Extended;
    }
    set_profile(&w, |_| {});
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    assert!(desired(&plan).model_catalog.is_some());
    assert_eq!(
        w.v3.builder.calls.lock().unwrap().last().unwrap().consumer,
        CodexVersion::new(0, 177, 1)
    );
    assert!(
        !keys(&plan.warnings).contains(&"switch.models.menu_catalog_later".to_owned()),
        "{:?}",
        keys(&plan.warnings)
    );

    // Routed mixed models also build a catalog file with the CLI.
    sw.router_install(RouterInstallRequest {
        members: vec![ProfileId::new("work")],
    })
    .await
    .unwrap();
    let plan = sw.plan(router_on_request()).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    assert!(desired(&plan).model_catalog.is_some());

    // 2. PersistentBudget builds a file for a CLI version that reads it.
    let w = World::new();
    cli_only(&w, "/usr/local/bin/codex", Some("0.177.4"), Some(2));
    *w.app.bundled_dump.lock().unwrap() =
        v3::bundled_dump(&["gpt-6.3-astra", "gpt-6.2-sol"], false);
    w.v3.builder
        .budgeted
        .lock()
        .unwrap()
        .push("gpt-6.3-astra".into());
    set_profile(&w, |p| {
        p.persistent_limit = PersistentLimit {
            hours: Some(48),
            renew: None,
        };
    });
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    assert!(desired(&plan).model_catalog.is_some());
    assert_eq!(
        w.v3.builder.calls.lock().unwrap()[0].consumer,
        CodexVersion::new(0, 177, 4)
    );
}

// ---------------------------------------------------------------------------
// Start-up check after CLI upgrades and when an app is installed later
// ---------------------------------------------------------------------------

#[tokio::test]
async fn cli_only_startup_check_handles_unchanged_accepted_and_refused_upgrades() {
    let w = World::new();
    cli_only(&w, "/opt/node/bin/codex", Some("0.177.1"), Some(3));
    let sw = w.switcher();
    let f1 = applied_cli_with_catalog(&w, &sw).await;

    // 1. Version unchanged: nothing checked, nothing rewritten, no notices.
    let preflights_before = w.app.preflights.lock().unwrap().len();
    let applies_before = applies(&w);
    let report = sw.recover().await.unwrap();
    assert_eq!(w.app.preflights.lock().unwrap().len(), preflights_before);
    assert_eq!(applies(&w), applies_before);
    assert!(report.notices.is_empty(), "{:?}", report.notices);

    // 2. CLI upgraded to 0.177.4 and accepts the existing file: record moves,
    // no rewrite, no notices, and a second recover does nothing.
    w.app.binaries.lock().unwrap()[0].version = Some(CodexVersion::new(0, 177, 4));
    let report = sw.recover().await.unwrap();
    assert_eq!(
        w.app.preflights.lock().unwrap().len(),
        preflights_before + 1
    );
    assert_eq!(applies(&w), applies_before);
    assert!(report.notices.is_empty(), "{:?}", report.notices);
    let preflights_after_accept = w.app.preflights.lock().unwrap().len();
    let report = sw.recover().await.unwrap();
    assert_eq!(
        w.app.preflights.lock().unwrap().len(),
        preflights_after_accept,
        "updated record prevents repeated checks"
    );
    assert!(report.notices.is_empty(), "{:?}", report.notices);

    // 3. CLI upgraded to 0.178.0 and refuses the old file (rebuilt one loads):
    // reports `cli_changed` and `catalog_rebuilt_cli` (not `consumer_changed`
    // or `catalog_rebuilt`), rebuilds for 0.178.0.
    w.app.binaries.lock().unwrap()[0].version = Some(CodexVersion::new(0, 178, 0));
    w.app.refused_catalogs.lock().unwrap().push(f1.clone());
    let report = sw.recover().await.unwrap();
    let k = keys(&report.notices);
    assert!(k.contains(&"switch.models.cli_changed".to_owned()), "{k:?}");
    assert!(
        k.contains(&"switch.models.catalog_rebuilt_cli".to_owned()),
        "{k:?}"
    );
    assert!(
        !k.contains(&"switch.models.consumer_changed".to_owned()),
        "{k:?}"
    );
    assert!(
        !k.contains(&"switch.models.catalog_rebuilt".to_owned()),
        "{k:?}"
    );
    assert_eq!(applies(&w), applies_before + 1);
    assert_eq!(
        w.v3.builder.calls.lock().unwrap().last().unwrap().consumer,
        CodexVersion::new(0, 178, 0)
    );
    let rebuilt_notice = report
        .notices
        .iter()
        .find(|n| n.text.key == "switch.models.catalog_rebuilt_cli")
        .unwrap();
    let en = messages::catalog(Locale::En).text(&rebuilt_notice.text);
    let zh = messages::catalog(Locale::ZhCn).text(&rebuilt_notice.text);
    assert!(en.contains("restart Codex"), "{en}");
    assert!(!en.contains("ChatGPT"), "{en}");
    assert!(zh.contains("重启 Codex"), "{zh}");
    assert!(!zh.contains("ChatGPT"), "{zh}");

    // 4. Next upgrade refuses both the existing file and any rebuilt file:
    // catalog is dropped and `cli_changed` + `catalog_dropped` are reported.
    w.app.binaries.lock().unwrap()[0].version = Some(CodexVersion::new(0, 179, 0));
    *w.app.preflight_error.lock().unwrap() = Some(Error::parse(
        "model_catalog_json",
        "unknown field `deprecated`",
    ));
    let report = sw.recover().await.unwrap();
    let k = keys(&report.notices);
    assert!(k.contains(&"switch.models.cli_changed".to_owned()), "{k:?}");
    assert!(
        k.contains(&"switch.models.catalog_dropped".to_owned()),
        "{k:?}"
    );
    assert_eq!(applies(&w), applies_before + 2);
}

#[tokio::test]
async fn an_app_installed_later_triggers_the_existing_app_startup_check() {
    let w = World::new();
    cli_only(&w, "/usr/local/bin/codex", Some("0.177.1"), Some(0));
    let sw = w.switcher();
    let f1 = applied_cli_with_catalog(&w, &sw).await;

    // Later, the user installs the ChatGPT desktop app bundling a different
    // Codex version that refuses the CLI-built catalog file.
    w.app.installs.lock().unwrap().push(AppInstall {
        id: "chatgpt".into(),
        variant: AppVariant::ChatGpt,
        path: PathBuf::from("/opt/chatgpt"),
        executable: PathBuf::from("/opt/chatgpt/ChatGPT"),
        app_version: Some("26.1212".into()),
        bundled_codex: Some(PathBuf::from("/opt/chatgpt/resources/codex")),
        bundled_codex_version: Some(CodexVersion::parse("0.178.0-alpha.5").unwrap()),
    });
    w.app.refused_catalogs.lock().unwrap().push(f1);
    let report = sw.recover().await.unwrap();
    let k = keys(&report.notices);
    assert!(
        k.contains(&"switch.models.consumer_changed".to_owned()),
        "{k:?}"
    );
    assert!(
        k.contains(&"switch.models.catalog_rebuilt".to_owned()),
        "{k:?}"
    );
    assert_eq!(
        w.v3.builder.calls.lock().unwrap().last().unwrap().consumer,
        CodexVersion::parse("0.178.0-alpha.5").unwrap()
    );
}

// ---------------------------------------------------------------------------
// ModelsView agreement on CLI-only machines
// ---------------------------------------------------------------------------

#[tokio::test]
async fn models_view_agrees_with_planner_on_cli_only_machines() {
    let w = World::new();
    cli_only(&w, "/opt/node/bin/codex", Some("0.177.1"), Some(3));
    w.profiles.set.lock().unwrap().settings.app_speed_menu = true;
    set_profile(&w, |_| {});
    let sw = w.switcher();

    // 1. With only AppSpeedMenu on: CLI's version & bundled list are used,
    // and no "file is written at the next switch" note is shown.
    let view = sw
        .models_view(ModelsViewRequest {
            profile_id: Some(ProfileId::new("work")),
            refresh: false,
        })
        .await
        .unwrap();
    assert_eq!(
        view.list.source,
        ModelListSource::Bundled {
            codex_version: CodexVersion::new(0, 177, 1)
        }
    );
    assert_eq!(
        w.prober.model_list_versions.lock().unwrap().last().cloned(),
        Some(Some("0.177.1".into()))
    );
    assert_eq!(view.catalog_file, CatalogFileStatus::NotNeeded);
    assert!(
        !keys(&view.notes).contains(&"switch.models.catalog_next_switch".to_owned()),
        "{:?}",
        keys(&view.notes)
    );

    // 2. With an applied catalog file and a later CLI upgrade: ModelsView
    // reports `cli_changed` (not `consumer_changed`).
    applied_cli_with_catalog(&w, &sw).await;
    w.app.binaries.lock().unwrap()[0].version = Some(CodexVersion::new(0, 178, 0));
    sw.monitor().invalidate();
    let view = sw
        .models_view(ModelsViewRequest {
            profile_id: Some(ProfileId::new("work")),
            refresh: false,
        })
        .await
        .unwrap();
    let k = keys(&view.notes);
    assert!(k.contains(&"switch.models.cli_changed".to_owned()), "{k:?}");
    assert!(
        !k.contains(&"switch.models.consumer_changed".to_owned()),
        "{k:?}"
    );
}
