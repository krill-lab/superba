//! The prompts through the service, with the real config engine: the
//! developer instructions of the profile an edit goes to (the applied one,
//! else the first key-based one; written by the next switch like any other
//! Codex setting), and the global `AGENTS.md` (saved after an encrypted
//! backup, read back, refused when it changed since it was read, cleared,
//! `AGENTS.override.md` named).

#![allow(missing_docs)]

mod fakes;

use std::sync::Arc;
use std::time::Duration;

use fakes::*;
use superba_core::prompts::DEVELOPER_INSTRUCTIONS;
use superba_core::{
    AgentsMdSave, BackupSource, Error, ExecuteOptions, NoEvents, OutcomeStatus, ProfileId,
    SafeDefaults, SaveReason, SettingEntry, SettingValue, SettingsEdit, SwitchRequest,
    SwitchService,
};
use superba_switch::{Switcher, Tuning};

const TEXT: &str =
    "Answer in 中文.\nQuote \"exact\" names; keep C:\\paths and \"\"\" as they are.\n";

fn switcher(w: &World) -> Switcher {
    let mut deps = w.deps();
    deps.config = Arc::new(superba_config::TomlConfigEngine::with_clock(
        w.ctx.clone(),
        w.clock.clone(),
    ));
    Switcher::with_tuning(
        deps,
        Tuning {
            poll: Duration::from_millis(10),
            verify_timeout: Duration::from_millis(200),
            launch_verify_timeout: Duration::from_millis(200),
            stable: Duration::ZERO,
            reask_after: Duration::from_secs(60),
            plan_cache: 16,
            windows_app: false,
        },
    )
}

async fn switch_to(sw: &Switcher, profile: &str) {
    let plan = sw
        .plan(SwitchRequest::profile(ProfileId::new(profile)))
        .await
        .unwrap();
    assert!(plan.choices.is_empty() && !plan.is_blocked(), "{plan:?}");
    let outcome = sw
        .execute(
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
        .unwrap();
    assert_eq!(outcome.status, OutcomeStatus::Switched);
}

fn world() -> World {
    let w = World::new();
    std::fs::create_dir_all(w.ctx.codex_home().root()).unwrap();
    std::fs::write(
        w.ctx.codex_home().config_toml(),
        "# mine\nmodel = \"gpt-5.5\"\n",
    )
    .unwrap();
    w
}

#[tokio::test]
async fn developer_instructions_follow_the_settings_engine() {
    let w = world();
    let sw = switcher(&w);

    // Nothing applied yet: the first key-based profile, not applied.
    let view = sw.prompts(None).await.unwrap();
    assert_eq!(view.developer.profile_id, Some(ProfileId::new("work")));
    assert!(!view.developer.applied);
    assert_eq!(view.developer.managed, None);
    assert_eq!(view.developer.read_only, None);
    assert_eq!(view.developer.config_path, w.ctx.codex_home().config_toml());

    switch_to(&sw, "work").await;
    let view = sw.prompts(None).await.unwrap();
    assert!(view.developer.applied);
    assert_eq!(view.developer.text(), None);

    // Stored in the profile like `spb settings set`; written by the switch.
    sw.edit_settings(SettingsEdit {
        set: vec![(DEVELOPER_INSTRUCTIONS.into(), SettingValue::from(TEXT))],
        ..SettingsEdit::default()
    })
    .await
    .unwrap();
    let view = sw.prompts(None).await.unwrap();
    assert_eq!(view.developer.text(), Some(TEXT));
    assert!(view.developer.waiting(), "saved, not written yet");
    assert_eq!(view.developer.current, None);

    w.clock.advance(Duration::from_secs(60));
    switch_to(&sw, "work").await;
    let view = sw.prompts(None).await.unwrap();
    assert_eq!(view.developer.current.as_deref(), Some(TEXT));
    assert!(!view.developer.waiting());
    let config = std::fs::read_to_string(w.ctx.codex_home().config_toml()).unwrap();
    assert!(config.starts_with("# mine\n"), "{config}");

    // Clear = managed as removed: the next switch deletes the key.
    sw.edit_settings(SettingsEdit {
        reset: vec![DEVELOPER_INSTRUCTIONS.into()],
        ..SettingsEdit::default()
    })
    .await
    .unwrap();
    let view = sw.prompts(None).await.unwrap();
    assert_eq!(view.developer.managed, Some(SettingEntry::Unset));
    assert!(view.developer.waiting());
    w.clock.advance(Duration::from_secs(60));
    switch_to(&sw, "work").await;
    let view = sw.prompts(None).await.unwrap();
    assert_eq!(view.developer.current, None);
    assert!(
        !std::fs::read_to_string(w.ctx.codex_home().config_toml())
            .unwrap()
            .contains(DEVELOPER_INSTRUCTIONS)
    );
}

#[tokio::test]
async fn a_profile_named_must_hold_settings() {
    let w = world();
    let sw = switcher(&w);
    let err = sw.prompts(Some(ProfileId::new("nope"))).await.unwrap_err();
    assert!(matches!(err, Error::NotFound { .. }), "{err:?}");
    let view = sw.prompts(Some(ProfileId::new("work"))).await.unwrap();
    assert_eq!(view.developer.profile_name.as_deref(), Some("work"));
}

#[tokio::test]
async fn agents_md_is_saved_after_a_backup_and_cleared() {
    let w = world();
    let sw = switcher(&w);
    let path = w.ctx.codex_home().agents_md();
    let view = sw.prompts(None).await.unwrap();
    assert_eq!(view.agents.path, path);
    assert!(!view.agents.exists());
    assert!(view.agents.backups.is_empty());

    let saved = sw
        .save_agents_md(AgentsMdSave {
            text: Some(TEXT.into()),
            base_sha256: None,
            reason: SaveReason::Edit,
        })
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), TEXT);
    assert!(saved.backup.is_none() && !saved.unchanged);
    assert!(
        saved
            .notes
            .iter()
            .any(|n| n.text.key == "prompts.agents.effect"),
        "{saved:?}"
    );

    let view = sw.prompts(None).await.unwrap();
    assert_eq!(view.agents.text.as_deref(), Some(TEXT));
    assert_eq!(view.agents.sha256, saved.sha256);

    // Somebody else changes it: the stale save is refused and changes nothing.
    std::fs::write(&path, "by hand\n").unwrap();
    let err = sw
        .save_agents_md(AgentsMdSave {
            text: Some("from Superba\n".into()),
            base_sha256: view.agents.sha256.clone(),
            reason: SaveReason::Edit,
        })
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Conflict { .. }), "{err:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "by hand\n");

    // Read again, then clear: the text is kept as a backup and comes back.
    let view = sw.prompts(None).await.unwrap();
    w.clock.advance(Duration::from_secs(60));
    let cleared = sw
        .save_agents_md(AgentsMdSave {
            text: None,
            base_sha256: view.agents.sha256.clone(),
            reason: SaveReason::Edit,
        })
        .await
        .unwrap();
    assert!(!path.exists());
    let backup = cleared.backup.expect("backed up before deleting");
    assert_eq!(backup.source, BackupSource::BeforeEdit);
    let view = sw.prompts(None).await.unwrap();
    assert_eq!(view.agents.backups.first(), Some(&backup));
    let contents = sw.agents_md_backup(&backup.id).await.unwrap();
    assert_eq!(contents.text.as_deref(), Some("by hand\n"));

    // A restore is a save of the backup's text, recorded as such.
    std::fs::write(&path, "newer\n").unwrap();
    let view = sw.prompts(None).await.unwrap();
    let restored = sw
        .save_agents_md(AgentsMdSave {
            text: contents.text.clone(),
            base_sha256: view.agents.sha256.clone(),
            reason: SaveReason::Restore {
                backup: backup.id.clone(),
            },
        })
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "by hand\n");
    assert_eq!(
        restored.backup.map(|b| b.source),
        Some(BackupSource::BeforeRestore {
            restored: backup.id.clone()
        })
    );
}

#[tokio::test]
async fn an_override_with_text_is_named() {
    let w = world();
    let sw = switcher(&w);
    std::fs::write(w.ctx.codex_home().agents_override_md(), "wins\n").unwrap();
    let view = sw.prompts(None).await.unwrap();
    assert!(view.agents.overridden());
    let saved = sw
        .save_agents_md(AgentsMdSave {
            text: Some("global\n".into()),
            base_sha256: None,
            reason: SaveReason::Edit,
        })
        .await
        .unwrap();
    assert!(
        saved
            .notes
            .iter()
            .any(|n| n.text.key == "prompts.agents.overridden"),
        "{saved:?}"
    );
}
