//! v2 planning over in-memory fakes: auth Auto, line priority, Codex settings
//! (plans, preview, settings page, edits), router mode and its watchdog.

#![allow(missing_docs)]

mod fakes;

use std::sync::Arc;
use std::time::Duration;

use fakes::*;
use pretty_assertions::assert_eq;
use superba_core::{
    AuthMode, BlockReason, CatalogFeature, CatalogKey, CatalogSnapshot, ChangeReason, CodexVersion,
    Error, ExecuteOptions, FeatureStage, KeyAccess, NoEvents, ProfileId, ResolvedMode, RestartKind,
    RouterInstallRequest, RouterWatchState, SafeDefaults, SettingEntry, SettingEnumValue,
    SettingKind, SettingValue, SettingsEdit, SettingsScope, SettingsViewRequest, StaticCatalog,
    SwitchIntent, SwitchPlan, SwitchRequest, SwitchService, TargetId,
};
use superba_switch::{Switcher, Tuning};

fn req(profile: &str) -> SwitchRequest {
    SwitchRequest::profile(ProfileId::new(profile))
}

#[tokio::test]
async fn router_line_switch_reloads_even_when_the_provider_order_is_unchanged() {
    let w = World::new();
    w.set_session(None);
    set_profile(&w, |p| {
        p.set_line_priority(["cn-fast".into(), "cdn".into(), "overseas".into()])
    });
    let sw = w.switcher();
    router_on(&sw).await;
    let mut request = req("work");
    request.intent = SwitchIntent::Profile {
        profile_id: "work".into(),
        line_id: Some("overseas".into()),
        auth_mode: None,
    };
    let plan = sw.plan(request).await.unwrap();
    assert!(!plan.is_blocked(), "{plan:?}");
    assert_eq!(
        w.router.written.lock().unwrap().last().unwrap().members[0].lines[0].id,
        "cn-fast",
        "planning must not apply the line"
    );
    let result = sw
        .execute(
            plan,
            ExecuteOptions::default(),
            Arc::new(SafeDefaults),
            Arc::new(NoEvents),
        )
        .await
        .unwrap();
    assert_ne!(result.status, superba_core::OutcomeStatus::Failed);
    let written = w.router.written.lock().unwrap();
    let order: Vec<_> = written.last().unwrap().members[0]
        .lines
        .iter()
        .map(|l| l.id.as_str())
        .collect();
    assert_eq!(order, ["overseas", "cn-fast", "cdn"]);
    assert_eq!(
        w.profiles
            .set
            .lock()
            .unwrap()
            .profile(&ProfileId::new("work"))
            .unwrap()
            .line_id,
        Some("overseas".into())
    );
}

#[tokio::test]
async fn saving_provider_line_order_rewrites_the_running_router() {
    let w = World::new();
    let sw = w.switcher();
    router_on(&sw).await;
    let mut profile = sw
        .profile_set()
        .await
        .unwrap()
        .profile(&ProfileId::new("work"))
        .unwrap()
        .clone();
    profile.set_line_priority(["cdn".into(), "cn-fast".into(), "overseas".into()]);
    sw.save_profile(profile, None).await.unwrap();
    assert_eq!(
        w.router.written.lock().unwrap().last().unwrap().members[0].lines[0].id,
        "cdn"
    );
    assert!(w.calls().iter().any(|c| c.starts_with("router.rewrite")));
}

#[tokio::test]
async fn disabling_a_provider_line_rewrites_the_running_router_without_it() {
    let w = World::new();
    let sw = w.switcher();
    router_on(&sw).await;
    let mut profile = sw
        .profile_set()
        .await
        .unwrap()
        .profile(&ProfileId::new("work"))
        .unwrap()
        .clone();
    let site = superba_core::catalog::krill_site();
    profile
        .set_line_disabled(&site, &"overseas".into(), true)
        .unwrap();
    sw.save_profile(profile.clone(), None).await.unwrap();
    let ids = |w: &World| -> Vec<String> {
        w.router.written.lock().unwrap().last().unwrap().members[0]
            .lines
            .iter()
            .map(|l| l.id.clone())
            .collect()
    };
    assert!(!ids(&w).contains(&"overseas".to_owned()), "{:?}", ids(&w));
    assert_eq!(ids(&w).len(), 2);
    assert!(w.calls().iter().any(|c| c.starts_with("router.rewrite")));
    // Enabling it again puts it back at its place in the order.
    profile
        .set_line_disabled(&site, &"overseas".into(), false)
        .unwrap();
    sw.save_profile(profile.clone(), None).await.unwrap();
    assert_eq!(ids(&w).len(), 3);
    assert_eq!(ids(&w)[0], "overseas");
}

#[tokio::test]
async fn a_direct_switch_never_uses_a_disabled_line() {
    let w = World::new();
    let sw = w.switcher();
    let mut profile = sw
        .profile_set()
        .await
        .unwrap()
        .profile(&ProfileId::new("work"))
        .unwrap()
        .clone();
    let site = superba_core::catalog::krill_site();
    profile
        .set_line_disabled(&site, &"cdn".into(), true)
        .unwrap();
    sw.save_profile(profile, None).await.unwrap();
    let mut request = req("work");
    request.intent = SwitchIntent::Profile {
        profile_id: "work".into(),
        line_id: Some("cdn".into()),
        auth_mode: None,
    };
    let err = sw.plan(request).await.unwrap_err();
    assert!(err.to_string().contains("disabled"), "{err}");
}

fn tuning() -> Tuning {
    Tuning {
        poll: Duration::from_millis(10),
        verify_timeout: Duration::from_millis(200),
        launch_verify_timeout: Duration::from_millis(200),
        stable: Duration::ZERO,
        reask_after: Duration::from_secs(60),
        plan_cache: 16,
        windows_app: false,
    }
}

fn catalog() -> StaticCatalog {
    let snapshot = |v: &str| {
        let mut verbosity = CatalogKey::new("model_verbosity", SettingKind::Enum);
        verbosity.enum_values = ["low", "medium", "high"]
            .into_iter()
            .map(|v| SettingEnumValue {
                value: v.into(),
                description: None,
            })
            .collect();
        verbosity.description = Some("Verbosity of the model's answers.".into());
        CatalogSnapshot::new(CodexVersion::parse(v).unwrap())
            .with_key(verbosity)
            .with_feature(CatalogFeature {
                key: "fast_mode".into(),
                config_path: "features.fast_mode".into(),
                stage: FeatureStage::Stable,
                default_enabled: false,
                name: None,
                menu_description: None,
            })
            .with_feature(CatalogFeature {
                key: "lab".into(),
                config_path: "features.lab".into(),
                stage: FeatureStage::UnderDevelopment,
                default_enabled: false,
                name: None,
                menu_description: None,
            })
    };
    StaticCatalog::new([snapshot("0.162.0-alpha.17.2"), snapshot("0.162.0")])
}

fn switcher_with_catalog(w: &World) -> Switcher {
    let mut deps = w.deps();
    deps.catalog = Arc::new(catalog());
    deps.explain_zh = Arc::new(|path: &str| (path == "model_verbosity").then(|| "人工撰写".into()));
    Switcher::with_tuning(deps, tuning())
}

/// Edit the `work` profile as a v2 profile (only its own Codex settings).
fn set_profile(w: &World, f: impl FnOnce(&mut superba_core::Profile)) {
    let mut set = w.profiles.set.lock().unwrap();
    let p = set
        .profiles
        .iter_mut()
        .find(|p| p.id.as_str() == "work")
        .unwrap();
    f(p);
}

fn desired(plan: &SwitchPlan) -> &superba_core::ResolvedProfile {
    plan.config
        .as_ref()
        .and_then(|c| c.desired.as_ref())
        .expect("config plan")
}

fn token(plan: &SwitchPlan) -> (AuthMode, String) {
    match &desired(plan).mode {
        ResolvedMode::Token {
            auth, endpoints, ..
        } => (*auth, endpoints.openai_base_url.to_string()),
        other => panic!("unexpected mode {other:?}"),
    }
}

fn warning_keys(plan: &SwitchPlan) -> Vec<String> {
    plan.warnings.iter().map(|n| n.text.key.clone()).collect()
}

fn unusable(line: &str) -> superba_core::LineCaps {
    superba_core::LineCaps {
        reachable: false,
        codex_path: None,
        ..good_caps("krill", line)
    }
}

// --- auth Auto and line priority -----------------------------------------------------

#[tokio::test]
async fn an_unusable_primary_line_falls_back_to_the_next_line_in_priority() {
    let w = World::new();
    set_profile(&w, |p| {
        p.set_line_priority(["cn-fast".into(), "cdn".into(), "overseas".into()])
    });
    w.prober
        .caps
        .lock()
        .unwrap()
        .insert("cn-fast".into(), unusable("cn-fast"));
    w.prober.caps.lock().unwrap().insert(
        "cdn".into(),
        superba_core::LineCaps {
            key_access: Some(KeyAccess::AccessPointDenied),
            ..good_caps("krill", "cdn")
        },
    );
    let plan = w.switcher().plan(req("work")).await.unwrap();
    assert!(!plan.primary.is_blocked(), "{:?}", plan.primary);
    assert_eq!(
        plan.to.line_id.as_ref().map(|l| l.as_str()),
        Some("overseas")
    );
    assert!(token(&plan).1.starts_with(OVERSEAS));
    let fallback = plan
        .warnings
        .iter()
        .find(|n| n.text.key == "switch.warn.line_fallback")
        .expect("fallback note");
    assert_eq!(
        fallback
            .text
            .nested
            .iter()
            .find(|(k, _)| k == "line")
            .map(|(_, v)| v.fallback.as_str()),
        Some("Overseas")
    );
    let probes: Vec<_> = w
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("prober.probe_with_key"))
        .collect();
    assert_eq!(
        probes,
        [
            "prober.probe_with_key cn-fast",
            "prober.probe_with_key cdn",
            "prober.probe_with_key overseas"
        ]
    );
}

#[tokio::test]
async fn an_explicit_line_never_falls_back_and_the_last_line_reports_its_blocks() {
    let w = World::new();
    set_profile(&w, |p| {
        p.set_line_priority(["cn-fast".into(), "overseas".into()])
    });
    w.prober
        .caps
        .lock()
        .unwrap()
        .insert("cn-fast".into(), unusable("cn-fast"));
    let mut r = req("work");
    r.intent = SwitchIntent::Profile {
        profile_id: ProfileId::new("work"),
        line_id: Some("cn-fast".into()),
        auth_mode: None,
    };
    let plan = w.switcher().plan(r).await.unwrap();
    assert!(plan.primary.is_blocked());

    w.prober
        .caps
        .lock()
        .unwrap()
        .insert("overseas".into(), unusable("overseas"));
    let plan = w.switcher().plan(req("work")).await.unwrap();
    assert!(matches!(
        plan.primary,
        RestartKind::Blocked { ref reasons }
            if reasons == &vec![BlockReason::LineUnavailable { line_id: "overseas".into() }]
    ));
}

#[tokio::test]
async fn overrides_are_stored_as_primary_line_and_manual_auth() {
    let w = World::new();
    set_profile(&w, |p| {
        p.set_line_priority(["overseas".into(), "cdn".into()])
    });
    let sw = w.switcher();
    let mut r = req("work");
    r.intent = SwitchIntent::Profile {
        profile_id: ProfileId::new("work"),
        line_id: Some("cdn".into()),
        auth_mode: Some(AuthMode::ApiKey),
    };
    let plan = sw.plan(r).await.unwrap();
    sw.execute(
        plan,
        ExecuteOptions::default(),
        Arc::new(SafeDefaults),
        Arc::new(NoEvents),
    )
    .await
    .unwrap();
    let set = w.profiles.set.lock().unwrap().clone();
    let p = set.profile(&ProfileId::new("work")).unwrap();
    assert_eq!(
        p.line_priority(),
        vec!["cdn".into(), "overseas".into()] as Vec<superba_core::LineId>
    );
    assert_eq!(p.auth_mode, AuthMode::ApiKey);
}

// --- Codex settings ------------------------------------------------------------------

#[tokio::test]
async fn profile_settings_are_planned_per_home_and_previewed() {
    let w = World::new();
    set_profile(&w, |p| {
        p.codex_settings.set("features.fast_mode", true).unwrap();
        p.codex_settings.set("model_verbosity", "high").unwrap();
        p.codex_settings.unset("features.lab").unwrap();
    });
    let sw = switcher_with_catalog(&w);
    let plan = sw.plan(req("work")).await.unwrap();
    let settings = &desired(&plan).settings;
    assert_eq!(
        settings.get("features.fast_mode"),
        Some(&SettingEntry::Set(SettingValue::Bool(true)))
    );
    assert_eq!(
        settings.get("model_verbosity"),
        Some(&SettingEntry::Set(SettingValue::from("high")))
    );
    let ps = sw.plan_settings(&plan.id).await.unwrap();
    assert_eq!(ps.targets.len(), 1);
    assert_eq!(ps.targets[0].home, Some(TargetId::local()));
    assert_eq!(ps.targets[0].consumers.len(), 2, "app and CLI");
    let fast = ps
        .changes
        .iter()
        .find(|c| c.path == "features.fast_mode")
        .expect("previewed");
    assert_eq!(fast.to.as_deref(), Some("true"));
    assert_eq!(fast.reason, ChangeReason::Setting);
    assert_eq!(fast.target, TargetId::local());
    assert!(sw.plan_settings("nope").await.is_err());
}

#[tokio::test]
async fn remote_settings_go_only_through_a_sync_that_reads_the_hosts_config_and_owned_keys() {
    let w = World::new();
    set_profile(&w, |p| {
        p.codex_settings.set("model_verbosity", "high").unwrap();
    });
    w.remote
        .hosts
        .lock()
        .unwrap()
        .push(remote_host("dev", Some("h-dev")));
    // The user keeps a table where the setting wants a plain value.
    *w.remote.config_toml.lock().unwrap() = Some("[model_verbosity]\nx = 1\n".into());
    let sw = w.switcher();
    let mut r = req("work");
    r.targets.remotes = vec![TargetId::remote("dev")];
    let plan = sw.plan(r.clone()).await.unwrap();
    let ps = sw.plan_settings(&plan.id).await.unwrap();
    // v0.3: a switch changes only the host's connection, never its settings.
    assert!(
        !ps.targets
            .iter()
            .any(|t| t.home == Some(TargetId::remote("dev")))
    );
    let local = ps
        .targets
        .iter()
        .find(|t| t.home == Some(TargetId::local()))
        .unwrap();
    assert!(local.apply.get("model_verbosity").is_some());

    // The sync preview filters for the host and keeps the user's table.
    let sync = sw.host_sync_plan(&TargetId::remote("dev")).await.unwrap();
    let row = sync
        .rows
        .iter()
        .find(|r| r.path == "model_verbosity")
        .expect("a row for the setting");
    assert!(
        matches!(
            &row.action,
            superba_core::HostSyncAction::Skip {
                reason: superba_core::SkipReason::ShapeConflict { .. }
            }
        ),
        "{row:?}"
    );
    assert!(!row.selected);

    // A value Superba wrote there itself is not the user's.
    *w.remote.owned_paths.lock().unwrap() = vec!["model_verbosity".into()];
    let sync = sw.host_sync_plan(&TargetId::remote("dev")).await.unwrap();
    let row = sync
        .rows
        .iter()
        .find(|r| r.path == "model_verbosity")
        .unwrap();
    assert_eq!(row.action, superba_core::HostSyncAction::Write);
    assert!(row.selected);
}

#[tokio::test]
async fn invalid_settings_are_skipped_with_a_note() {
    let w = World::new();
    set_profile(&w, |p| {
        p.codex_settings.set("model_verbosity", "loud").unwrap();
    });
    let sw = switcher_with_catalog(&w);
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(desired(&plan).settings.get("model_verbosity").is_none());
    assert!(
        warning_keys(&plan).contains(&"switch.warn.setting_skipped".to_owned()),
        "{:?}",
        warning_keys(&plan)
    );
}

#[tokio::test]
async fn the_settings_view_lists_catalog_rows_with_values_and_hides_advanced_ones() {
    let w = World::new();
    std::fs::create_dir_all(w.ctx.codex_home().root()).unwrap();
    std::fs::write(
        w.ctx.codex_home().config_toml(),
        "model_verbosity = \"low\"\n[features]\nfast_mode = false\n",
    )
    .unwrap();
    set_profile(&w, |p| {
        p.codex_settings.set("features.fast_mode", true).unwrap();
        p.codex_settings.set("custom.thing", 1i64).unwrap();
    });
    applied(&w, "work");
    let sw = switcher_with_catalog(&w);
    let view = sw
        .settings_view(SettingsViewRequest::default())
        .await
        .unwrap();
    assert_eq!(view.scope, SettingsScope::Computer);
    assert_eq!(view.profile_id, Some(ProfileId::new("work")));
    assert_eq!(view.config_path, Some(w.ctx.codex_home().config_toml()));
    let paths: Vec<_> = view.rows.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "custom.thing",
            "features.fast_mode",
            "model_verbosity",
            // Superba's own setting, for every Codex it knows.
            "superba.video_tools",
        ]
    );
    let verbosity = view
        .rows
        .iter()
        .find(|r| r.path == "model_verbosity")
        .unwrap();
    assert_eq!(verbosity.current.as_deref(), Some("\"low\""));
    assert_eq!(verbosity.zh.as_deref(), Some("人工撰写"));
    assert_eq!(verbosity.support.len(), 2);
    let fast = view
        .rows
        .iter()
        .find(|r| r.path == "features.fast_mode")
        .unwrap();
    assert_eq!(
        fast.managed,
        Some(SettingEntry::Set(SettingValue::Bool(true)))
    );
    assert_eq!(
        fast.feature.as_ref().map(|f| f.stage),
        Some(FeatureStage::Stable)
    );
    assert!(
        view.rows
            .iter()
            // Superba's own settings bring their own text.
            .filter(|r| !r.path.starts_with("superba."))
            .all(|r| r.zh.is_none() || r.path == "model_verbosity")
    );

    let advanced = sw
        .settings_view(SettingsViewRequest {
            advanced: true,
            paths: vec!["features".into()],
            ..SettingsViewRequest::default()
        })
        .await
        .unwrap();
    let paths: Vec<_> = advanced.rows.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(paths, ["features.fast_mode", "features.lab"]);
    assert!(advanced.rows[1].advanced);
}

/// Mark `id` as the profile applied on this computer.
fn applied(w: &World, id: &str) {
    w.config.state.lock().unwrap().active = Some(superba_core::ActiveState {
        profile_id: Some(ProfileId::new(id)),
        site_id: None,
        line_id: None,
        auth_mode: None,
        generation: 1,
        applied_at: superba_core::Timestamp(T0),
    });
}

fn note_keys(view: &superba_core::SettingsView) -> Vec<String> {
    view.notes.iter().map(|n| n.text.key.clone()).collect()
}

fn with_builtins(w: &World) {
    w.profiles
        .set
        .lock()
        .unwrap()
        .profiles
        .extend(superba_core::catalog::builtin_profiles());
}

#[tokio::test]
async fn the_computer_view_needs_no_profile_and_reads_config_toml() {
    // User bug 72: `spb settings list` on a fresh install failed with "add a
    // profile first"; the settings page shows config.toml without one.
    let w = World::new();
    std::fs::create_dir_all(w.ctx.codex_home().root()).unwrap();
    std::fs::write(
        w.ctx.codex_home().config_toml(),
        "model_verbosity = \"high\"\n",
    )
    .unwrap();
    set_profile(&w, |p| {
        p.codex_settings.set("model_verbosity", "low").unwrap();
    });
    w.profiles.set.lock().unwrap().profiles.clear();
    let sw = switcher_with_catalog(&w);
    let view = sw
        .settings_view(SettingsViewRequest::default())
        .await
        .unwrap();
    assert_eq!(view.scope, SettingsScope::Computer);
    assert_eq!(view.profile_id, None);
    assert_eq!(note_keys(&view), ["switch.settings.computer_none"]);
    let verbosity = view
        .rows
        .iter()
        .find(|r| r.path == "model_verbosity")
        .unwrap();
    assert_eq!(verbosity.current.as_deref(), Some("\"high\""));
    assert!(view.rows.iter().all(|r| r.managed.is_none()));

    // The official login applied: config.toml's own values, explained; a
    // key-based profile that is not applied is not mixed in.
    let w = World::new();
    set_profile(&w, |p| {
        p.codex_settings.set("model_verbosity", "low").unwrap();
    });
    with_builtins(&w);
    applied(&w, "official");
    let sw = switcher_with_catalog(&w);
    let view = sw
        .settings_view(SettingsViewRequest::default())
        .await
        .unwrap();
    assert_eq!(view.profile_id, None);
    assert_eq!(note_keys(&view), ["switch.settings.computer_official"]);
    assert!(view.rows.iter().all(|r| r.managed.is_none()));
    applied(&w, "original");
    let view = sw
        .settings_view(SettingsViewRequest::default())
        .await
        .unwrap();
    assert_eq!(note_keys(&view), ["switch.settings.computer_original"]);
}

#[tokio::test]
async fn a_profile_view_lists_its_own_settings_and_built_ins_explain_why_they_have_none() {
    let w = World::new();
    set_profile(&w, |p| {
        p.codex_settings.set("model_verbosity", "low").unwrap();
    });
    with_builtins(&w);
    let sw = switcher_with_catalog(&w);
    let view = sw
        .settings_view(SettingsViewRequest {
            profile_id: Some(ProfileId::new("work")),
            ..SettingsViewRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(view.scope, SettingsScope::Profile);
    assert_eq!(view.profile_id, Some(ProfileId::new("work")));
    let paths: Vec<_> = view.rows.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(paths, ["model_verbosity"], "only its own settings");
    // `spb settings get PATH --profile work` finds a key it does not keep.
    let view = sw
        .settings_view(SettingsViewRequest {
            profile_id: Some(ProfileId::new("work")),
            paths: vec!["features.fast_mode".into()],
            advanced: true,
        })
        .await
        .unwrap();
    assert_eq!(view.rows.len(), 1);
    assert_eq!(view.rows[0].managed, None);

    for (id, key, kind) in [
        (
            "official",
            "switch.settings.builtin_official",
            superba_core::BuiltinProfile::Official,
        ),
        (
            "original",
            "switch.settings.builtin_original",
            superba_core::BuiltinProfile::Original,
        ),
    ] {
        let view = sw
            .settings_view(SettingsViewRequest {
                profile_id: Some(ProfileId::new(id)),
                ..SettingsViewRequest::default()
            })
            .await
            .unwrap();
        assert_eq!(view.builtin, Some(kind));
        assert!(view.rows.is_empty(), "{id}");
        assert_eq!(note_keys(&view), [key]);
    }
    let e = sw
        .settings_view(SettingsViewRequest {
            profile_id: Some(ProfileId::new("nope")),
            ..SettingsViewRequest::default()
        })
        .await
        .unwrap_err();
    assert!(matches!(e, Error::NotFound { .. }), "{e}");
}

#[tokio::test]
async fn edits_go_to_the_applied_key_based_profile_never_to_a_built_in_one() {
    let w = World::new();
    with_builtins(&w);
    let sw = switcher_with_catalog(&w);
    let edit = |profile: Option<&str>| SettingsEdit {
        profile_id: profile.map(ProfileId::new),
        set: vec![("model_verbosity".into(), "medium".into())],
        ..SettingsEdit::default()
    };
    // Nothing applied, then the official login: nowhere to store it.
    let e = sw.edit_settings(edit(None)).await.unwrap_err();
    assert!(matches!(e, Error::Invalid { .. }), "{e}");
    applied(&w, "official");
    let e = sw.edit_settings(edit(None)).await.unwrap_err();
    assert!(e.to_string().contains("official login"), "{e}");
    let e = sw.edit_settings(edit(Some("official"))).await.unwrap_err();
    assert!(e.to_string().contains("built-in"), "{e}");
    // Named explicitly, a key-based profile takes it while another is applied.
    let report = sw.edit_settings(edit(Some("work"))).await.unwrap();
    assert_eq!(report.profile.id.as_str(), "work");
    // Applied: edits without --profile go there.
    applied(&w, "work");
    let report = sw
        .edit_settings(SettingsEdit {
            reset: vec!["model_verbosity".into()],
            ..SettingsEdit::default()
        })
        .await
        .unwrap();
    assert_eq!(report.profile.id.as_str(), "work");
    assert_eq!(
        report.profile.codex_settings.get("model_verbosity"),
        Some(&SettingEntry::Unset)
    );
}

#[tokio::test]
async fn edits_are_validated_against_the_catalog() {
    let w = World::new();
    applied(&w, "work");
    let sw = switcher_with_catalog(&w);
    let report = sw
        .edit_settings(SettingsEdit {
            set: vec![
                ("features.fast_mode".into(), SettingValue::Bool(true)),
                ("model_verbosity".into(), "medium".into()),
            ],
            reset: vec!["features.lab".into()],
            ..SettingsEdit::default()
        })
        .await
        .unwrap();
    let s = &report.profile.codex_settings;
    assert_eq!(
        s.get("features.fast_mode"),
        Some(&SettingEntry::Set(SettingValue::Bool(true)))
    );
    assert_eq!(s.get("features.lab"), Some(&SettingEntry::Unset));
    let stored = w.profiles.set.lock().unwrap().clone();
    assert_eq!(
        &stored
            .profile(&ProfileId::new("work"))
            .unwrap()
            .codex_settings,
        s
    );

    for (path, value) in [
        ("model_verbosity", SettingValue::from("loud")),
        ("no.such.key", SettingValue::Bool(true)),
        ("features.fast_mode", SettingValue::from("yes")),
    ] {
        let e = sw
            .edit_settings(SettingsEdit {
                set: vec![(path.into(), value)],
                ..SettingsEdit::default()
            })
            .await
            .unwrap_err();
        assert!(matches!(e, Error::Invalid { .. }), "{path}: {e}");
    }
    // Reserved paths belong to the connection.
    let e = sw
        .edit_settings(SettingsEdit {
            set: vec![("openai_base_url".into(), "https://x.example".into())],
            force: true,
            ..SettingsEdit::default()
        })
        .await
        .unwrap_err();
    assert!(matches!(e, Error::Invalid { .. }), "{e}");
    let forced = sw
        .edit_settings(SettingsEdit {
            set: vec![("no.such.key".into(), SettingValue::Bool(true))],
            forget: vec!["features.lab".into()],
            force: true,
            ..SettingsEdit::default()
        })
        .await
        .unwrap();
    assert!(forced.profile.codex_settings.contains("no.such.key"));
    assert!(!forced.profile.codex_settings.contains("features.lab"));
    assert!(!forced.notes.is_empty());
}

// --- router mode ---------------------------------------------------------------------

async fn router_on(sw: &Switcher) {
    sw.router_install(RouterInstallRequest {
        members: vec![ProfileId::new("work")],
    })
    .await
    .unwrap();
    sw.router_set_enabled(true).await.unwrap();
}

#[tokio::test]
async fn router_install_builds_members_with_keys_and_refuses_the_official_login() {
    let w = World::new();
    let sw = w.switcher();
    let e = sw
        .router_install(RouterInstallRequest {
            members: vec![ProfileId::new("official")],
        })
        .await
        .unwrap_err();
    assert!(matches!(e, Error::Invalid { .. }), "{e}");
    let e = sw.router_set_enabled(true).await.unwrap_err();
    assert!(matches!(e, Error::Invalid { .. }), "no members yet: {e}");
    router_on(&sw).await;
    assert_eq!(
        *w.router.configs.lock().unwrap(),
        vec![vec!["work".to_owned()]]
    );
    let view = sw.router_status().await.unwrap();
    assert!(view.settings.enabled && view.running && view.installed);
    assert!(
        !view.codex_routed,
        "Codex is pointed at it only by a switch"
    );
    assert_eq!(view.members[0].profile_id.as_str(), "work");
}

#[tokio::test]
async fn router_mode_points_the_local_home_at_the_router_with_a_local_key() {
    let w = World::new();
    let sw = w.switcher();
    router_on(&sw).await;
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.primary.is_blocked(), "{:?}", plan.primary);
    let (auth, base) = token(&plan);
    assert_eq!(auth, AuthMode::ApiKey);
    assert_eq!(base, FakeRouter::base_url(18_431));
    match &desired(&plan).mode {
        ResolvedMode::Token { key, .. } => assert_eq!(key.expose(), ROUTER_TOKEN),
        _ => unreachable!(),
    }
    assert!(warning_keys(&plan).contains(&"switch.warn.router_mode".to_owned()));
    assert_eq!(plan.to.label.key, "switch.destination.router");
    // An API key over plain HTTP loopback: no auth address, no certificate.
    assert!(plan.env.is_none());
    assert!(plan.certificate_env.is_none());
    assert!(
        !w.calls()
            .iter()
            .any(|c| c.starts_with("prober.probe_with_key")),
        "lines are the router's business"
    );
    // Execute: Codex now goes through the router.
    sw.execute(
        plan,
        ExecuteOptions {
            allow_full_restart: true,
            ..ExecuteOptions::default()
        },
        Arc::new(SafeDefaults),
        Arc::new(NoEvents),
    )
    .await
    .unwrap();
    assert!(sw.router_status().await.unwrap().codex_routed);
}

#[tokio::test]
async fn switching_profiles_in_router_mode_reorders_members_without_a_restart() {
    let w = World::new();
    w.profiles.set.lock().unwrap().profiles.push(krill_profile(
        "second",
        Some("cdn"),
        AuthMode::ApiKey,
    ));
    w.secrets
        .map
        .lock()
        .unwrap()
        .insert("profile:second".into(), "sk-second-key-2222".into());
    let sw = w.switcher();
    sw.router_install(RouterInstallRequest {
        members: vec![ProfileId::new("work"), ProfileId::new("second")],
    })
    .await
    .unwrap();
    sw.router_set_enabled(true).await.unwrap();
    let plan = sw.plan(req("work")).await.unwrap();
    sw.execute(
        plan,
        ExecuteOptions {
            allow_full_restart: true,
            ..ExecuteOptions::default()
        },
        Arc::new(SafeDefaults),
        Arc::new(NoEvents),
    )
    .await
    .unwrap();
    *w.config.noop_plan.lock().unwrap() = true;
    let plan = sw.plan(req("second")).await.unwrap();
    assert_eq!(plan.primary, RestartKind::None, "{:?}", plan.primary);
    sw.execute(
        plan,
        ExecuteOptions {
            allow_full_restart: true,
            ..ExecuteOptions::default()
        },
        Arc::new(SafeDefaults),
        Arc::new(NoEvents),
    )
    .await
    .unwrap();
    assert_eq!(
        w.router.configs.lock().unwrap().last().unwrap(),
        &vec!["second".to_owned(), "work".to_owned()]
    );
    assert_eq!(
        w.profiles.set.lock().unwrap().settings.router.members,
        vec![ProfileId::new("second"), ProfileId::new("work")]
    );
}

#[tokio::test]
async fn a_dead_router_blocks_router_mode_switches() {
    let w = World::new();
    let sw = w.switcher();
    router_on(&sw).await;
    *w.router.up.lock().unwrap() = false;
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(matches!(
        plan.primary,
        RestartKind::Blocked { ref reasons }
            if reasons.iter().any(|r| matches!(r, BlockReason::RouterUnavailable { .. }))
    ));
}

/// Ticket 16234: router mode stored as on, Codex on the official login, and
/// the router gone behind it (its service removed, a stale `runtime.json`
/// left: the endpoint still reads, nothing answers).
async fn stale_router_mode(w: &World, sw: &Switcher) {
    router_on(sw).await;
    superba_switch::router::RouterControl::uninstall(w.router.as_ref())
        .await
        .unwrap();
    let mut state = w.config.state.lock().unwrap();
    state.auth = superba_core::AuthShape::ChatGpt {
        email: Some("me@example.com".into()),
        account_id: Some("acct-live".into()),
    };
    state.openai_base_url = None;
}

#[tokio::test]
async fn a_switch_with_router_mode_on_and_no_router_connects_directly_and_turns_it_off() {
    let w = World::new();
    let sw = w.switcher();
    stale_router_mode(&w, &sw).await;
    let view = sw.router_status().await.unwrap();
    assert!(view.settings.enabled && !view.installed && !view.running && !view.codex_routed);

    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.primary.is_blocked(), "{:?}", plan.primary);
    assert!(token(&plan).1.starts_with(OVERSEAS), "{:?}", token(&plan));
    let warnings = warning_keys(&plan);
    assert!(
        warnings.contains(&"switch.warn.router_gone".to_owned()),
        "{warnings:?}"
    );
    assert!(!warnings.contains(&"switch.warn.router_mode".to_owned()));
    let outcome = sw
        .execute(
            plan,
            ExecuteOptions {
                allow_full_restart: true,
                ..ExecuteOptions::default()
            },
            Arc::new(SafeDefaults),
            Arc::new(NoEvents),
        )
        .await
        .unwrap();
    assert_eq!(
        outcome.status,
        superba_core::OutcomeStatus::Switched,
        "{:?}",
        outcome.notices
    );
    let view = sw.router_status().await.unwrap();
    assert!(!view.settings.enabled, "router mode is stored as off");
    assert!(!view.codex_routed);
}

#[tokio::test]
async fn an_explicit_router_on_switch_still_needs_the_router() {
    let w = World::new();
    let sw = w.switcher();
    stale_router_mode(&w, &sw).await;
    let mut request = req("work");
    request.intent = SwitchIntent::Router { enable: true };
    let plan = sw.plan(request).await.unwrap();
    assert!(matches!(
        plan.primary,
        RestartKind::Blocked { ref reasons }
            if reasons.iter().any(|r| matches!(r, BlockReason::RouterUnavailable { .. }))
    ));
}

#[tokio::test]
async fn the_watchdog_turns_off_router_mode_with_no_router_behind_it() {
    let w = World::new();
    let sw = w.switcher();
    stale_router_mode(&w, &sw).await;
    let before = w.config.state.lock().unwrap().clone();
    // Within the grace period nothing changes (an install may be under way).
    let tick = sw.router_watch().await.unwrap();
    assert_eq!(tick.state, RouterWatchState::Inactive);
    assert!(tick.notes.is_empty(), "{tick:?}");
    w.clock.advance(Duration::from_secs(10));
    assert!(sw.router_watch().await.unwrap().notes.is_empty());
    assert!(sw.router_status().await.unwrap().settings.enabled);
    w.clock.advance(Duration::from_secs(15));
    let tick = sw.router_watch().await.unwrap();
    assert_eq!(tick.state, RouterWatchState::Inactive);
    assert!(tick.outcome.is_none(), "nothing is switched");
    let keys: Vec<&str> = tick.notes.iter().map(|n| n.text.key.as_str()).collect();
    assert_eq!(keys, ["switch.router_mode.stale_off"]);
    assert!(!sw.router_status().await.unwrap().settings.enabled);
    assert_eq!(
        *w.config.state.lock().unwrap(),
        before,
        "Codex is not touched"
    );
    // Said once.
    w.clock.advance(Duration::from_secs(30));
    assert!(sw.router_watch().await.unwrap().notes.is_empty());
}

#[tokio::test]
async fn the_watchdog_leaves_router_mode_on_while_its_service_is_installed() {
    let w = World::new();
    let sw = w.switcher();
    stale_router_mode(&w, &sw).await;
    // Installed but down: its service manager restarts it.
    *w.router.installed.lock().unwrap() = true;
    sw.router_watch().await.unwrap();
    w.clock.advance(Duration::from_secs(60));
    let tick = sw.router_watch().await.unwrap();
    assert_eq!(tick.state, RouterWatchState::Inactive);
    assert!(tick.notes.is_empty(), "{tick:?}");
    assert!(sw.router_status().await.unwrap().settings.enabled);
}

#[tokio::test]
async fn remote_hosts_stay_direct_in_router_mode() {
    let w = World::new();
    w.remote
        .hosts
        .lock()
        .unwrap()
        .push(remote_host("dev", Some("ssh:dev")));
    let sw = w.switcher();
    router_on(&sw).await;
    let mut r = req("work");
    r.targets.remotes = vec![TargetId::new("ssh:dev")];
    let plan = sw.plan(r).await.unwrap();
    assert_eq!(token(&plan).1, FakeRouter::base_url(18_431));
    let remote = plan.remotes.first().expect("remote plan");
    match &remote.desired.as_ref().unwrap().mode {
        ResolvedMode::Token { endpoints, key, .. } => {
            assert!(endpoints.openai_base_url.as_str().starts_with(OVERSEAS));
            assert_eq!(key.expose(), KEY);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn disabling_router_mode_switches_back_to_direct_and_uninstall_needs_it() {
    let w = World::new();
    let sw = w.switcher();
    router_on(&sw).await;
    let plan = sw.plan(req("work")).await.unwrap();
    sw.execute(
        plan,
        ExecuteOptions {
            allow_full_restart: true,
            ..ExecuteOptions::default()
        },
        Arc::new(SafeDefaults),
        Arc::new(NoEvents),
    )
    .await
    .unwrap();
    let e = sw.router_uninstall().await.unwrap_err();
    assert!(matches!(e, Error::Conflict { .. }), "{e}");
    sw.router_set_enabled(false).await.unwrap();
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(token(&plan).1.starts_with(OVERSEAS));
    sw.execute(
        plan,
        ExecuteOptions {
            allow_full_restart: true,
            ..ExecuteOptions::default()
        },
        Arc::new(SafeDefaults),
        Arc::new(NoEvents),
    )
    .await
    .unwrap();
    let view = sw.router_uninstall().await.unwrap();
    assert!(!view.installed && !view.running && !view.codex_routed);
    assert!(w.calls().contains(&"router.uninstall".to_owned()));
}

#[tokio::test]
async fn the_watchdog_falls_back_to_direct_mode_after_the_grace_period() {
    let w = World::new();
    let sw = w.switcher();
    assert_eq!(
        sw.router_watch().await.unwrap().state,
        RouterWatchState::Inactive
    );
    router_on(&sw).await;
    let plan = sw.plan(req("work")).await.unwrap();
    sw.execute(
        plan,
        ExecuteOptions {
            allow_full_restart: true,
            ..ExecuteOptions::default()
        },
        Arc::new(SafeDefaults),
        Arc::new(NoEvents),
    )
    .await
    .unwrap();
    assert_eq!(
        sw.router_watch().await.unwrap().state,
        RouterWatchState::Healthy
    );
    *w.router.up.lock().unwrap() = false;
    let tick = sw.router_watch().await.unwrap();
    assert!(
        matches!(tick.state, RouterWatchState::Suspect { .. }),
        "{tick:?}"
    );
    w.clock.advance(Duration::from_secs(10));
    assert!(matches!(
        sw.router_watch().await.unwrap().state,
        RouterWatchState::Suspect { .. }
    ));
    w.clock.advance(Duration::from_secs(15));
    let tick = sw.router_watch().await.unwrap();
    assert!(
        matches!(tick.state, RouterWatchState::FellBack { .. }),
        "{tick:?}"
    );
    assert!(tick.outcome.is_some(), "{tick:?}");
    let view = sw.router_status().await.unwrap();
    assert!(!view.settings.enabled);
    assert!(!view.codex_routed, "Codex is back on a direct line");
    assert_eq!(
        sw.router_watch().await.unwrap().state,
        RouterWatchState::Inactive
    );
}

async fn route_codex(sw: &Switcher) {
    let plan = sw.plan(req("work")).await.unwrap();
    sw.execute(
        plan,
        ExecuteOptions {
            allow_full_restart: true,
            ..ExecuteOptions::default()
        },
        Arc::new(SafeDefaults),
        Arc::new(NoEvents),
    )
    .await
    .unwrap();
    assert!(sw.router_status().await.unwrap().codex_routed);
}

#[tokio::test]
async fn an_earlier_router_port_is_not_current_but_still_blocks_uninstall() {
    let w = World::new();
    let sw = w.switcher();
    router_on(&sw).await;
    route_codex(&sw).await;
    // The router's configuration moved to another port; Codex did not follow.
    *w.router.port.lock().unwrap() = Some(19_000);
    let view = sw.router_status().await.unwrap();
    assert!(!view.codex_routed, "the current listener no longer matches");
    let e = sw.router_uninstall().await.unwrap_err();
    assert!(matches!(e, Error::Conflict { .. }), "{e}");
    // An unrelated loopback base URL with another key is not the router.
    w.config.state.lock().unwrap().auth = superba_core::AuthShape::ApiKey {
        key_last4: "9999".into(),
    };
    assert!(!sw.router_status().await.unwrap().codex_routed);
}

#[tokio::test]
async fn a_failed_fallback_keeps_router_mode_on_and_is_retried() {
    let w = World::new();
    let sw = w.switcher();
    router_on(&sw).await;
    route_codex(&sw).await;
    *w.router.up.lock().unwrap() = false;
    *w.config.fail_apply.lock().unwrap() = Some(Error::other("disk full"));
    assert!(matches!(
        sw.router_watch().await.unwrap().state,
        RouterWatchState::Suspect { .. }
    ));
    w.clock.advance(Duration::from_secs(25));
    let tick = sw.router_watch().await.unwrap();
    assert!(tick.error.is_some(), "{tick:?}");
    assert!(
        matches!(tick.state, RouterWatchState::Suspect { .. }),
        "{tick:?}"
    );
    assert!(
        w.profiles.set.lock().unwrap().settings.router.enabled,
        "router mode stays on until the direct switch succeeded"
    );
    assert!(sw.router_status().await.unwrap().codex_routed);

    // The next ticks keep watching and fall back once the switch works.
    *w.config.fail_apply.lock().unwrap() = None;
    assert!(matches!(
        sw.router_watch().await.unwrap().state,
        RouterWatchState::Suspect { .. }
    ));
    w.clock.advance(Duration::from_secs(25));
    let tick = sw.router_watch().await.unwrap();
    assert!(
        matches!(tick.state, RouterWatchState::FellBack { .. }),
        "{tick:?}"
    );
    let view = sw.router_status().await.unwrap();
    assert!(!view.settings.enabled && !view.codex_routed);
}

#[tokio::test]
async fn the_fallback_keeps_owned_keys_the_app_changed() {
    let w = World::new();
    let sw = w.switcher();
    router_on(&sw).await;
    route_codex(&sw).await;
    w.config.state.lock().unwrap().drift = vec![superba_core::KeyChange {
        path: "model".into(),
        before: Some("\"gpt-5.5\"".into()),
        after: Some("\"gpt-6\"".into()),
    }];
    *w.router.up.lock().unwrap() = false;
    sw.router_watch().await.unwrap();
    w.clock.advance(Duration::from_secs(25));
    let tick = sw.router_watch().await.unwrap();
    assert!(
        matches!(tick.state, RouterWatchState::FellBack { .. }),
        "{tick:?}"
    );
    assert!(!sw.router_status().await.unwrap().codex_routed);
}

#[tokio::test]
async fn deleting_or_rekeying_a_router_member_updates_the_routers_keys() {
    let w = World::new();
    w.profiles.set.lock().unwrap().profiles.push(krill_profile(
        "second",
        Some("cdn"),
        AuthMode::ApiKey,
    ));
    w.secrets
        .map
        .lock()
        .unwrap()
        .insert("profile:second".into(), "sk-second-key-2222".into());
    let sw = w.switcher();
    sw.router_install(RouterInstallRequest {
        members: vec![ProfileId::new("work"), ProfileId::new("second")],
    })
    .await
    .unwrap();
    sw.router_set_enabled(true).await.unwrap();
    route_codex(&sw).await;

    // A new key for a member reaches the router's key file.
    let second = w
        .profiles
        .set
        .lock()
        .unwrap()
        .profile(&ProfileId::new("second"))
        .cloned()
        .unwrap();
    sw.save_profile(second, Some(superba_core::Secret::new("sk-rotated-3333")))
        .await
        .unwrap();
    assert!(w.calls().contains(&"router.rewrite work,second".to_owned()));

    // Deleting a member drops it (and its key) from the router.
    sw.delete_profile(&ProfileId::new("second")).await.unwrap();
    assert_eq!(
        w.router.configs.lock().unwrap().last().unwrap(),
        &vec!["work".to_owned()]
    );
    assert_eq!(
        w.profiles.set.lock().unwrap().settings.router.members,
        vec![ProfileId::new("work")]
    );
    assert!(
        sw.router_install(RouterInstallRequest::default())
            .await
            .is_ok()
    );

    // The last member cannot go while Codex goes through the router.
    let e = sw
        .delete_profile(&ProfileId::new("work"))
        .await
        .unwrap_err();
    assert!(matches!(e, Error::Conflict { .. }), "{e}");
    assert!(
        w.profiles
            .set
            .lock()
            .unwrap()
            .profile(&ProfileId::new("work"))
            .is_some()
    );

    // Once Codex is direct, deleting it removes the router and its key file.
    let mut off = req("work");
    off.intent = SwitchIntent::Router { enable: false };
    let plan = sw.plan(off).await.unwrap();
    sw.execute(
        plan,
        ExecuteOptions {
            allow_full_restart: true,
            ..ExecuteOptions::default()
        },
        Arc::new(SafeDefaults),
        Arc::new(NoEvents),
    )
    .await
    .unwrap();
    sw.delete_profile(&ProfileId::new("work")).await.unwrap();
    assert!(w.calls().contains(&"router.uninstall".to_owned()));
    let set = w.profiles.set.lock().unwrap().clone();
    assert!(set.settings.router.members.is_empty() && !set.settings.router.enabled);
}

#[tokio::test]
async fn router_mode_keeps_the_codex_model_name_for_mapped_sites() {
    let w = World::new();
    let sw = w.switcher();
    let base = url::Url::parse("https://api.acme.example/v1").unwrap();
    let mut site =
        superba_switch::new_compatible_site(superba_core::SiteId::new("acme"), "Acme", &base)
            .unwrap();
    site.model_map.insert("gpt-5.5".into(), "glm-4.6".into());
    sw.save_site(site).await.unwrap();
    let p = superba_core::Profile {
        site_id: superba_core::SiteId::new("acme"),
        line_id: None,
        model: superba_core::ModelDefaults {
            auto_compact: None,
            context_window: None,
            speed: None,
            model: Some("gpt-5.5".into()),
            reasoning_effort: None,
        },
        ..krill_profile("acme", None, AuthMode::ApiKey)
    };
    w.secrets
        .map
        .lock()
        .unwrap()
        .insert("profile:acme".into(), KEY.into());
    sw.save_profile(p, None).await.unwrap();
    sw.router_install(RouterInstallRequest {
        members: vec![ProfileId::new("acme"), ProfileId::new("work")],
    })
    .await
    .unwrap();
    sw.router_set_enabled(true).await.unwrap();
    *w.prober.models.lock().unwrap() = Ok(vec!["glm-4.6".into()]);
    let plan = sw.plan(req("acme")).await.unwrap();
    assert_eq!(token(&plan).1, FakeRouter::base_url(18_431));
    assert_eq!(
        desired(&plan).model.model.as_deref(),
        Some("gpt-5.5"),
        "the router maps names per member"
    );
    assert!(!warning_keys(&plan).contains(&"switch.warn.model_mapped".to_owned()));
}

#[tokio::test]
async fn the_router_intent_stores_router_mode_only_after_the_switch() {
    let w = World::new();
    let sw = w.switcher();
    let mut intent = req("work");
    intent.intent = SwitchIntent::Router { enable: true };
    let e = sw.plan(intent.clone()).await.unwrap_err();
    assert!(matches!(e, Error::Invalid { .. }), "no members yet: {e}");
    sw.router_install(RouterInstallRequest {
        members: vec![ProfileId::new("work")],
    })
    .await
    .unwrap();
    let plan = sw.plan(intent.clone()).await.unwrap();
    assert_eq!(token(&plan).1, FakeRouter::base_url(18_431));
    assert_eq!(
        plan.to.profile_id.as_ref().map(|p| p.as_str()),
        Some("work")
    );
    assert!(
        !w.profiles.set.lock().unwrap().settings.router.enabled,
        "planning stores nothing"
    );
    sw.execute(
        plan,
        ExecuteOptions {
            allow_full_restart: true,
            ..ExecuteOptions::default()
        },
        Arc::new(SafeDefaults),
        Arc::new(NoEvents),
    )
    .await
    .unwrap();
    assert!(w.profiles.set.lock().unwrap().settings.router.enabled);
    assert!(sw.router_status().await.unwrap().active());

    let mut off = req("work");
    off.intent = SwitchIntent::Router { enable: false };
    let plan = sw.plan(off).await.unwrap();
    assert!(token(&plan).1.starts_with(OVERSEAS));
    sw.execute(
        plan,
        ExecuteOptions {
            allow_full_restart: true,
            ..ExecuteOptions::default()
        },
        Arc::new(SafeDefaults),
        Arc::new(NoEvents),
    )
    .await
    .unwrap();
    let view = sw.router_status().await.unwrap();
    assert!(!view.settings.enabled && !view.codex_routed);
    let stored = w.profiles.set.lock().unwrap().clone();
    assert_eq!(
        stored
            .profile(&ProfileId::new("work"))
            .unwrap()
            .line_priority(),
        vec!["overseas".into()] as Vec<superba_core::LineId>,
        "router mode never changes the profile's lines"
    );
}

#[tokio::test]
async fn uninstalling_superba_removes_the_local_router_too() {
    let w = World::new();
    w.set_session(None);
    let sw = w.switcher();
    router_on(&sw).await;
    let mut r = req("work");
    r.intent = SwitchIntent::Uninstall {
        delete_backups: false,
        provider: Some(superba_core::ProviderRestore::KeepOpenai),
    };
    let plan = sw.plan(r).await.unwrap();
    let outcome = sw
        .execute(
            plan,
            ExecuteOptions {
                allow_full_restart: true,
                ..ExecuteOptions::default()
            },
            Arc::new(SafeDefaults),
            Arc::new(NoEvents),
        )
        .await
        .unwrap();
    assert_eq!(
        outcome.status,
        superba_core::OutcomeStatus::Switched,
        "{:?}",
        outcome.notices
    );
    assert!(w.calls().contains(&"router.uninstall".to_owned()));
    assert!(!w.profiles.set.lock().unwrap().settings.router.enabled);
}

// --- mixed login -----------------------------------------------------------------------

fn mixed_on(w: &World) {
    w.profiles.set.lock().unwrap().settings.router.mixed_login = true;
}

#[tokio::test]
async fn mixed_login_keeps_the_official_login_and_routes_only_model_traffic() {
    let w = World::new();
    let sw = w.switcher();
    router_on(&sw).await;
    mixed_on(&w);
    w.config.state.lock().unwrap().auth = superba_core::AuthShape::ChatGpt {
        email: Some("me@example.com".into()),
        account_id: Some("acct-live".into()),
    };
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.primary.is_blocked(), "{:?}", plan.primary);
    let (auth, base) = token(&plan);
    assert_eq!(auth, AuthMode::MixedOfficial);
    assert_eq!(base, FakeRouter::base_url(18_431));
    match &desired(&plan).mode {
        ResolvedMode::Token { endpoints, .. } => {
            assert_eq!(
                endpoints.openai_base_url.as_str(),
                FakeRouter::base_url(18_431)
            );
        }
        _ => unreachable!(),
    }
    let warnings = warning_keys(&plan);
    assert!(
        warnings.contains(&"switch.warn.mixed_login".to_owned()),
        "{warnings:?}"
    );
    assert!(!warnings.contains(&"switch.warn.router_mode".to_owned()));
    sw.execute(
        plan,
        ExecuteOptions {
            allow_full_restart: true,
            ..ExecuteOptions::default()
        },
        Arc::new(SafeDefaults),
        Arc::new(NoEvents),
    )
    .await
    .unwrap();
    assert_eq!(
        *w.router.official.lock().unwrap(),
        vec![Some("acct-live".to_owned())],
        "the router accepts the live account"
    );
}

#[tokio::test]
async fn mixed_login_uses_the_stashed_account_when_auth_json_holds_the_router_token() {
    let w = World::new();
    let sw = w.switcher();
    router_on(&sw).await;
    mixed_on(&w);
    *w.config.login_stash.lock().unwrap() = Some(superba_core::LoginStashInfo {
        stashed_at: superba_core::Timestamp::from_millis(1_800_000_000_000),
        last_refresh: None,
        id_token_exp: None,
        email: Some("me@example.com".into()),
        account_id: Some("acct-stash".into()),
        plan_type: None,
        added_at: None,
    });
    let plan = sw.plan(req("work")).await.unwrap();
    assert_eq!(token(&plan).0, AuthMode::MixedOfficial);
}

#[tokio::test]
async fn mixed_login_without_a_login_falls_back_to_the_router_token_and_says_so() {
    let w = World::new();
    let sw = w.switcher();
    router_on(&sw).await;
    mixed_on(&w);
    let plan = sw.plan(req("work")).await.unwrap();
    assert_eq!(token(&plan).0, AuthMode::ApiKey);
    let warnings = warning_keys(&plan);
    assert!(warnings.contains(&"switch.warn.mixed_login_no_login".to_owned()));
    assert!(warnings.contains(&"switch.warn.router_mode".to_owned()));
}

#[tokio::test]
async fn turning_mixed_login_off_stops_the_router_accepting_the_login() {
    let w = World::new();
    let sw = w.switcher();
    router_on(&sw).await;
    let plan = sw.plan(req("work")).await.unwrap();
    assert_eq!(token(&plan).0, AuthMode::ApiKey);
    sw.execute(
        plan,
        ExecuteOptions {
            allow_full_restart: true,
            ..ExecuteOptions::default()
        },
        Arc::new(SafeDefaults),
        Arc::new(NoEvents),
    )
    .await
    .unwrap();
    assert_eq!(*w.router.official.lock().unwrap(), vec![None]);
}
