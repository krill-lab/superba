//! Persistent mode's time limit, one of Superba's own settings: stored with
//! the profile, it asks for a model catalog file (Codex's own entries when
//! nothing else does) only when the app's Codex reads the budget and some entry
//! has one; a failure is a warning. `spb settings` and the settings service
//! list and edit it like the Codex settings, never in `config.toml`.

#![allow(missing_docs)]

mod fakes;

use fakes::*;
use pretty_assertions::assert_eq;
use superba_core::{
    CodexVersion, Error, KeySupport, ModelOverride, PersistentLimit, ProfileId, SettingEntry,
    SettingKind, SettingValue, SettingsEdit, SettingsScope, SettingsViewRequest, SwitchPlan,
    SwitchRequest, SwitchService,
};

const HOURS: &str = "superba.persistent_turn_budget.hours";
const RENEW: &str = "superba.persistent_turn_budget.renew";

fn req(profile: &str) -> SwitchRequest {
    SwitchRequest::profile(ProfileId::new(profile))
}

fn desired(plan: &SwitchPlan) -> &superba_core::ResolvedProfile {
    plan.config
        .as_ref()
        .and_then(|c| c.desired.as_ref())
        .expect("config plan")
}

fn warning_keys(plan: &SwitchPlan) -> Vec<String> {
    plan.warnings.iter().map(|n| n.text.key.clone()).collect()
}

/// Edit the `work` profile (Krill, API key).
fn set_profile(w: &World, f: impl FnOnce(&mut superba_core::Profile)) {
    let mut set = w.profiles.set.lock().unwrap();
    let p = set
        .profiles
        .iter_mut()
        .find(|p| p.id.as_str() == "work")
        .unwrap();
    f(p);
}

fn limit(hours: Option<u32>, renew: Option<bool>) -> PersistentLimit {
    PersistentLimit { hours, renew }
}

/// The app's (and the CLI's) Codex is `version`.
fn codex(w: &World, version: &str) {
    let v = CodexVersion::parse(version).unwrap();
    w.app.installs.lock().unwrap()[0].bundled_codex_version = Some(v.clone());
    w.app.binaries.lock().unwrap()[0].version = Some(v);
}

/// The app bundles gpt-6.3-astra, whose entry has a time budget.
fn bundles_astra(w: &World) {
    *w.app.bundled_dump.lock().unwrap() =
        v3::bundled_dump(&["gpt-6.3-astra", "gpt-6.2-sol"], false);
    w.v3.builder
        .budgeted
        .lock()
        .unwrap()
        .push("gpt-6.3-astra".into());
}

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

fn stored_limit(w: &World) -> PersistentLimit {
    w.profiles
        .set
        .lock()
        .unwrap()
        .profile(&ProfileId::new("work"))
        .unwrap()
        .persistent_limit
}

// ---------------------------------------------------------------------------
// The catalog file
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_time_limit_alone_writes_codex_own_entries_with_the_limit() {
    let w = World::new();
    codex(&w, "0.177.4");
    bundles_astra(&w);
    set_profile(&w, |p| p.persistent_limit = limit(Some(48), None));
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    let path = desired(&plan)
        .model_catalog
        .clone()
        .expect("a catalog file");
    assert!(
        path.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("models-")
    );
    let calls = w.v3.builder.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    // The consumer's bundled entries: the picker stays Codex's own.
    assert_eq!(calls[0].source, "bundled");
    assert_eq!(calls[0].slugs, ["gpt-6.3-astra", "gpt-6.2-sol"]);
    assert_eq!(calls[0].consumer, CodexVersion::parse("0.177.4").unwrap());
    assert_eq!(calls[0].persistent, limit(Some(48), None));
}

#[tokio::test]
async fn without_a_limit_nothing_changes() {
    let w = World::new();
    codex(&w, "0.177.4");
    bundles_astra(&w);
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    assert_eq!(desired(&plan).model_catalog, None);
    assert!(w.v3.builder.calls.lock().unwrap().is_empty());
    // Renewal on is upstream's behaviour: no file either.
    set_profile(&w, |p| p.persistent_limit = limit(None, Some(true)));
    let plan = sw.plan(req("work")).await.unwrap();
    assert_eq!(desired(&plan).model_catalog, None);
    assert!(w.v3.builder.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_codex_that_does_not_read_the_budget_gets_no_file_and_a_note() {
    // ChatGPT 26.1209.21633 bundles 0.177.0-alpha.2.1, which predates the field.
    for version in ["0.177.0-alpha.2.1", "0.162.0-alpha.17.2"] {
        let w = World::new();
        codex(&w, version);
        bundles_astra(&w);
        set_profile(&w, |p| p.persistent_limit = limit(Some(48), Some(false)));
        let sw = w.switcher();
        let plan = sw.plan(req("work")).await.unwrap();
        assert!(!plan.is_blocked(), "{version}: {:?}", plan.primary);
        assert_eq!(desired(&plan).model_catalog, None, "{version}");
        assert!(w.v3.builder.calls.lock().unwrap().is_empty(), "{version}");
        assert!(
            warning_keys(&plan).contains(&"models_note.persistent_not_read".to_owned()),
            "{version}: {:?}",
            warning_keys(&plan)
        );
    }
}

#[tokio::test]
async fn no_file_when_no_entry_has_a_budget() {
    let w = World::new();
    codex(&w, "0.177.1");
    set_profile(&w, |p| p.persistent_limit = limit(Some(48), None));
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    assert_eq!(w.v3.builder.calls.lock().unwrap().len(), 1);
    assert_eq!(desired(&plan).model_catalog, None);
    assert!(w.app.preflights.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_time_limit_catalog_that_cannot_be_made_is_a_warning_not_a_block() {
    let w = World::new();
    codex(&w, "0.177.4");
    bundles_astra(&w);
    set_profile(&w, |p| p.persistent_limit = limit(Some(48), None));
    *w.app.preflight_error.lock().unwrap() = Some(Error::parse(
        "model_catalog_json",
        "missing field `base_instructions`",
    ));
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    assert!(
        warning_keys(&plan).contains(&"switch.models.persistent_catalog_later".to_owned()),
        "{:?}",
        warning_keys(&plan)
    );
    assert_eq!(desired(&plan).model_catalog, None);
}

#[tokio::test]
async fn with_another_reason_the_limit_goes_into_that_catalog() {
    let w = World::new();
    codex(&w, "0.177.4");
    bundles_astra(&w);
    set_profile(&w, |p| {
        p.persistent_limit = limit(Some(12), Some(false));
        p.model_overrides.insert(
            "gpt-6.2-sol".into(),
            ModelOverride {
                context_window: Some(400_000),
                ..ModelOverride::default()
            },
        );
    });
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(desired(&plan).model_catalog.is_some());
    let call = w.v3.builder.calls.lock().unwrap()[0].clone();
    assert_eq!(call.persistent, limit(Some(12), Some(false)));
    // Per-model settings still need their file: a failure blocks as before.
    *w.app.preflight_error.lock().unwrap() =
        Some(Error::parse("model_catalog_json", "missing field `x`"));
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(plan.is_blocked());
}

#[tokio::test]
async fn with_the_personal_access_token_the_file_lists_the_sites_models() {
    // Codex reads the site's list with the token: a time-limit-only file
    // lists those models, not the bundled ones.
    let w = World::new();
    codex(&w, "0.177.4");
    bundles_astra(&w);
    let astra = serde_json::json!({
        "slug": "gpt-6.3-astra", "display_name": "GPT-6.3-Astra",
        "visibility": "list", "supported_in_api": true, "context_window": 272000,
        "service_tiers": [{"id": "priority", "name": "Fast", "description": ""}]
    });
    *w.prober.model_list.lock().unwrap() = Some(Ok(superba_core::ModelList {
        source: superba_core::ModelListSource::Upstream {
            path: "/backend-api/codex/models?client_version=0.177.4".into(),
            fetched_at: superba_core::Timestamp(0),
            etag: None,
        },
        models: vec![superba_switch::models::spec_from_entry(&astra).unwrap()],
        fallback_reason: None,
        sources: Vec::new(),
    }));
    set_profile(&w, |p| {
        p.persistent_limit = limit(Some(48), None);
        p.auth_mode = superba_core::AuthMode::Pat;
    });
    let sw = w.switcher();
    let plan = sw.plan(req("work")).await.unwrap();
    assert!(!plan.is_blocked(), "{:?}", plan.primary);
    assert!(desired(&plan).model_catalog.is_some());
    let calls = w.v3.builder.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].source, "native");
    assert_eq!(calls[0].slugs, ["gpt-6.3-astra"]);
    assert_eq!(calls[0].persistent, limit(Some(48), None));
}

#[tokio::test]
async fn the_models_page_counts_the_time_limits_file_only_where_codex_reads_it() {
    let next = "switch.models.catalog_next_switch".to_owned();
    let keys = |v: &superba_core::ModelsView| -> Vec<String> {
        v.notes.iter().map(|n| n.text.key.clone()).collect()
    };
    // The app's 0.162 Codex ignores the budget: no file to announce.
    for (version, announced) in [("0.162.0-alpha.17.2", false), ("0.177.4", true)] {
        let w = World::new();
        codex(&w, version);
        set_profile(&w, |p| p.persistent_limit = limit(Some(48), None));
        let view = w
            .switcher()
            .models_view(superba_core::ModelsViewRequest::default())
            .await
            .unwrap();
        assert_eq!(
            keys(&view).contains(&next),
            announced,
            "{version}: {:?}",
            keys(&view)
        );
    }
}

// ---------------------------------------------------------------------------
// Settings view and edits (`spb settings`)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_time_limit_is_edited_like_a_setting_and_stored_with_the_profile() {
    let mut w = World::new();
    w.common = vec![HOURS.into(), RENEW.into()];
    codex(&w, "0.177.4");
    applied(&w, "work");
    let sw = w.switcher();

    let report = sw
        .edit_settings(SettingsEdit {
            set: vec![
                (HOURS.into(), SettingValue::Integer(48)),
                (RENEW.into(), SettingValue::Bool(false)),
            ],
            ..SettingsEdit::default()
        })
        .await
        .unwrap();
    assert_eq!(
        report.profile.persistent_limit,
        limit(Some(48), Some(false))
    );
    assert!(report.profile.codex_settings.get(HOURS).is_none());
    assert!(report.profile.codex_settings.is_empty());
    assert_eq!(stored_limit(&w), limit(Some(48), Some(false)));
    assert!(report.notes.is_empty(), "{:?}", report.notes);

    let view = sw
        .settings_view(SettingsViewRequest::default())
        .await
        .unwrap();
    assert_eq!(view.scope, SettingsScope::Computer);
    let hours = view.rows.iter().find(|r| r.path == HOURS).unwrap();
    let key = hours.key.as_ref().unwrap();
    assert_eq!(key.kind, SettingKind::Integer);
    assert_eq!((key.minimum, key.maximum), (Some(1.0), Some(720.0)));
    assert_eq!(
        hours.managed,
        Some(SettingEntry::Set(SettingValue::Integer(48)))
    );
    assert_eq!(hours.current.as_deref(), Some("48"));
    assert!(hours.common);
    assert!(hours.zh.as_deref().unwrap().contains("持续模式"));
    assert!(
        hours
            .support
            .iter()
            .all(|s| s.support == KeySupport::Supported),
        "{:?}",
        hours.support
    );
    let renew = view.rows.iter().find(|r| r.path == RENEW).unwrap();
    assert_eq!(renew.key.as_ref().unwrap().kind, SettingKind::Boolean);
    assert_eq!(
        renew.key.as_ref().unwrap().default,
        Some(SettingValue::Bool(true))
    );
    assert_eq!(renew.current.as_deref(), Some("false"));

    // Reset and forget both clear the profile's value.
    let report = sw
        .edit_settings(SettingsEdit {
            reset: vec![HOURS.into()],
            forget: vec![RENEW.into()],
            ..SettingsEdit::default()
        })
        .await
        .unwrap();
    assert_eq!(report.profile.persistent_limit, PersistentLimit::default());
    assert_eq!(stored_limit(&w), PersistentLimit::default());
}

#[tokio::test]
async fn out_of_range_values_and_unknown_own_paths_are_refused() {
    let w = World::new();
    applied(&w, "work");
    let sw = w.switcher();
    for (path, value) in [
        (HOURS, SettingValue::Integer(0)),
        (HOURS, SettingValue::Integer(721)),
        (HOURS, SettingValue::String("24h".into())),
        (RENEW, SettingValue::Integer(1)),
        (
            "superba.persistent_turn_budget.minutes",
            SettingValue::Integer(5),
        ),
    ] {
        let e = sw
            .edit_settings(SettingsEdit {
                set: vec![(path.into(), value.clone())],
                force: true,
                ..SettingsEdit::default()
            })
            .await
            .unwrap_err();
        assert!(matches!(e, Error::Invalid { .. }), "{path} {value:?}: {e}");
    }
    assert_eq!(stored_limit(&w), PersistentLimit::default());
}

#[tokio::test]
async fn an_old_app_codex_hides_the_rows_until_one_is_set() {
    let w = World::new();
    applied(&w, "work");
    let sw = w.switcher();
    // The fake app bundles 0.162.0-alpha.17.2.
    let view = sw
        .settings_view(SettingsViewRequest::default())
        .await
        .unwrap();
    assert!(!view.rows.iter().any(|r| r.path == HOURS || r.path == RENEW));
    // Asked for by name, or set: listed, with the version that lacks it.
    let view = sw
        .settings_view(SettingsViewRequest {
            paths: vec![HOURS.into()],
            ..SettingsViewRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(view.rows.len(), 1);
    let report = sw
        .edit_settings(SettingsEdit {
            set: vec![(HOURS.into(), SettingValue::Integer(6))],
            ..SettingsEdit::default()
        })
        .await
        .unwrap();
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.text.key == "switch.settings.not_supported"),
        "{:?}",
        report.notes
    );
    let view = sw
        .settings_view(SettingsViewRequest::default())
        .await
        .unwrap();
    let hours = view.rows.iter().find(|r| r.path == HOURS).unwrap();
    assert!(
        hours
            .support
            .iter()
            .all(|s| s.support == KeySupport::Missing)
    );
}

#[tokio::test]
async fn a_profile_view_lists_the_limit_only_when_the_profile_has_one() {
    let w = World::new();
    codex(&w, "0.177.4");
    let sw = w.switcher();
    let request = SettingsViewRequest {
        profile_id: Some(ProfileId::new("work")),
        ..SettingsViewRequest::default()
    };
    let view = sw.settings_view(request.clone()).await.unwrap();
    assert!(!view.rows.iter().any(|r| r.path == HOURS));
    set_profile(&w, |p| p.persistent_limit = limit(Some(10), None));
    let view = sw.settings_view(request).await.unwrap();
    let hours = view.rows.iter().find(|r| r.path == HOURS).unwrap();
    // Not applied: no current value.
    assert_eq!(hours.current, None);
    assert_eq!(
        hours.managed,
        Some(SettingEntry::Set(SettingValue::Integer(10)))
    );
    assert!(!view.rows.iter().any(|r| r.path == RENEW));
}
