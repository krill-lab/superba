#![allow(missing_docs)]
//! The Prompts page: the developer instructions of a provider saved into its
//! profile (then the switch flow when it is applied, a toast otherwise),
//! cleared as removed; the global AGENTS.md saved, cleared, restored from a
//! backup, kept when it changed on disk; AGENTS.override.md and the budget
//! named; blank text never saved; the page fitting its rectangle in both
//! languages and themes.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use superba_core::prompts::PROMPT_MAX_BYTES;
use superba_core::{
    Locale, ProfileId, SaveReason, SettingEntry, SettingValue, SwitchService, Timestamp,
};
use superba_gui::i18n::Tr;
use superba_gui::pages::prompts::{self, Dialog, State, Tab};
use superba_gui::pages::{Action, Cx, Data, Page};
use support::fake::{FakeOptions, FakeService};
use support::fit::{SIZES, render_fit};

const TEXT: &str =
    "Answer in 中文.\nQuote \"exact\" names; keep C:\\paths and \"\"\" as they are.\n";

fn fake() -> Arc<FakeService> {
    Arc::new(FakeService::new(FakeOptions {
        fast: true,
        ..Default::default()
    }))
}

async fn data(service: &FakeService) -> Data {
    let mut data = Data {
        sites: service.sites().await.unwrap(),
        ..Data::default()
    };
    data.overview.finish(service.overview().await);
    data.profiles.finish(service.profile_set().await);
    data
}

fn with_cx<R>(
    service: &Arc<FakeService>,
    data: &Data,
    locale: Locale,
    f: impl FnOnce(&Cx<'_>) -> R,
) -> R {
    let tr = Tr::new(locale);
    let fonts = superba_gui::design::fonts::FontReport::default();
    let svc: Arc<dyn SwitchService> = service.clone();
    let cx = Cx {
        tr: &tr,
        pal: &superba_gui::design::tokens::LIGHT,
        data,
        busy: false,
        now: Timestamp::now(),
        fonts: &fonts,
        service: &svc,
        log: &[],
    };
    f(&cx)
}

/// Poll until the page's reads and saves are done; the actions it returned.
fn settle(state: &mut State, cx: &Cx<'_>) -> Vec<Action> {
    let mut out = Vec::new();
    let start = Instant::now();
    while state.poll(cx, &mut out) || state.view.is_none() {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "background work hangs"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    out
}

async fn loaded(service: &Arc<FakeService>) -> (Data, State) {
    let data = data(service).await;
    let mut state = State::default();
    with_cx(service, &data, Locale::En, |cx| settle(&mut state, cx));
    (data, state)
}

fn toast(out: &[Action]) -> Option<&str> {
    out.iter().find_map(|a| match a {
        Action::Toast { text, .. } => Some(text.as_str()),
        _ => None,
    })
}

// ------------------------------------------------------- developer instructions

#[tokio::test]
async fn developer_instructions_of_the_applied_provider_go_through_the_switch() {
    let service = fake();
    let (data, mut state) = loaded(&service).await;
    let view = state.view.clone().unwrap();
    assert_eq!(view.developer.profile_id, Some(ProfileId::new("krill")));
    assert!(view.developer.applied);
    assert_eq!(state.developer, "");

    state.developer = TEXT.into();
    assert_eq!(prompts::status(&state).pending, 1);
    let out = with_cx(&service, &data, Locale::En, |cx| {
        state.save_developer(cx, false);
        settle(&mut state, cx)
    });
    assert_eq!(
        service.stored_developer("krill"),
        Some(SettingEntry::Set(SettingValue::String(TEXT.into())))
    );
    assert!(
        out.iter().any(|a| matches!(
            a,
            Action::Switch { profile, line: None, auth: None } if profile.as_str() == "krill"
        )),
        "the switch flow previews and writes config.toml: {out:?}"
    );
    assert!(!state.developer_dirty());
    assert_eq!(prompts::status(&state).pending, 0);

    // Clear stores it as removed (the key is deleted when applied).
    let out = with_cx(&service, &data, Locale::En, |cx| {
        state.save_developer(cx, true);
        settle(&mut state, cx)
    });
    assert_eq!(service.stored_developer("krill"), Some(SettingEntry::Unset));
    assert!(out.iter().any(|a| matches!(a, Action::Switch { .. })));
    assert_eq!(state.developer, "");
}

#[tokio::test]
async fn another_provider_saves_for_later_and_blank_text_is_never_saved() {
    let service = fake();
    let mut relay = service
        .profile_set()
        .await
        .unwrap()
        .profile(&ProfileId::new("krill"))
        .cloned()
        .unwrap();
    relay.id = ProfileId::new("relay");
    relay.name = "Relay".into();
    service.save_profile(relay, None).await.unwrap();
    service.set_developer_current(Some("config.toml's own"));
    let (data, mut state) = loaded(&service).await;
    // Not managed by the applied provider: config.toml's own text is shown.
    assert_eq!(state.developer, "config.toml's own");

    with_cx(&service, &data, Locale::En, |cx| {
        state.select_profile(cx, ProfileId::new("relay"));
        settle(&mut state, cx);
    });
    let view = state.view.clone().unwrap();
    assert_eq!(view.developer.profile_name.as_deref(), Some("Relay"));
    assert!(!view.developer.applied);

    // Blank: blocked, nothing saved.
    state.developer = "  \n".into();
    let blocked = with_cx(&service, &data, Locale::En, |cx| {
        let why = state.developer_blocked(cx);
        state.save_developer(cx, false);
        settle(&mut state, cx);
        why
    });
    assert!(blocked.unwrap().contains("Clear it instead"));
    assert_eq!(service.stored_developer("relay"), None);
    // Too large: blocked too.
    state.developer = "x".repeat(PROMPT_MAX_BYTES + 1);
    assert!(with_cx(&service, &data, Locale::En, |cx| state
        .developer_blocked(cx)
        .is_some()));

    // While edited, the provider cannot change.
    with_cx(&service, &data, Locale::En, |cx| {
        state.select_profile(cx, ProfileId::new("krill"));
    });
    assert_eq!(
        state.view.as_ref().unwrap().developer.profile_id,
        Some(ProfileId::new("relay"))
    );

    state.developer = TEXT.into();
    let out = with_cx(&service, &data, Locale::En, |cx| {
        state.save_developer(cx, false);
        settle(&mut state, cx)
    });
    assert_eq!(
        service.stored_developer("relay"),
        Some(SettingEntry::Set(SettingValue::String(TEXT.into())))
    );
    assert!(!out.iter().any(|a| matches!(a, Action::Switch { .. })));
    assert!(
        toast(&out).is_some_and(|t| t.contains("Relay") && t.contains("applied")),
        "{out:?}"
    );
    // The applied provider is untouched.
    assert_eq!(service.stored_developer("krill"), None);
}

// ------------------------------------------------------------------ AGENTS.md

#[tokio::test]
async fn agents_md_is_saved_cleared_and_restored_from_a_backup() {
    let service = fake();
    service.set_agents_md(Some("old text\n"), None);
    let (data, mut state) = loaded(&service).await;
    assert_eq!(state.agents, "old text\n");

    state.tab = Tab::Agents;
    state.agents = TEXT.into();
    let out = with_cx(&service, &data, Locale::En, |cx| {
        prompts::command(&mut state, cx, "save", &mut Vec::new());
        settle(&mut state, cx)
    });
    assert_eq!(service.agents_md_text().as_deref(), Some(TEXT));
    assert_eq!(toast(&out), Some("Saved AGENTS.md."));
    assert!(!state.agents_dirty());
    assert_eq!(state.view.as_ref().unwrap().agents.backups.len(), 1);

    // Clear deletes it (after a backup).
    with_cx(&service, &data, Locale::En, |cx| {
        state.save_agents(cx, true);
        settle(&mut state, cx);
    });
    assert_eq!(service.agents_md_text(), None);
    assert_eq!(state.agents, "");
    let backups = state.view.as_ref().unwrap().agents.backups.clone();
    assert_eq!(backups.len(), 2);

    // Load the newest backup (the text before clearing) and save it.
    with_cx(&service, &data, Locale::En, |cx| {
        state.dialog = Some(Dialog::Backups);
        state.load_backup(cx, &backups[0].id);
        settle(&mut state, cx);
    });
    assert_eq!(state.agents, TEXT);
    assert_eq!(state.dialog, None);
    assert!(state.loaded_backup.is_some());
    with_cx(&service, &data, Locale::En, |cx| {
        state.save_agents(cx, false);
        settle(&mut state, cx);
    });
    assert_eq!(service.agents_md_text().as_deref(), Some(TEXT));
    assert_eq!(
        service.agents_md_saves().last().unwrap().reason,
        SaveReason::Restore {
            backup: backups[0].id.clone()
        }
    );
}

#[tokio::test]
async fn a_file_changed_on_disk_keeps_the_text_being_edited() {
    let service = fake();
    service.set_agents_md(Some("v1\n"), None);
    let (data, mut state) = loaded(&service).await;
    state.agents = "mine\n".into();
    service.set_agents_md(Some("by hand\n"), None);
    with_cx(&service, &data, Locale::En, |cx| {
        state.save_agents(cx, false);
        settle(&mut state, cx);
    });
    // Refused; the text stays, the change is named.
    assert_eq!(service.agents_md_text().as_deref(), Some("by hand\n"));
    assert_eq!(state.agents, "mine\n");
    assert!(state.agents_error.is_some());
    assert!(state.agents_changed);
    // Saving again replaces it, after a backup of the hand edit.
    with_cx(&service, &data, Locale::En, |cx| {
        state.save_agents(cx, false);
        settle(&mut state, cx);
    });
    assert_eq!(service.agents_md_text().as_deref(), Some("mine\n"));
    let backups = &state.view.as_ref().unwrap().agents.backups;
    assert_eq!(backups.len(), 1);
    assert_eq!(backups[0].size, "by hand\n".len() as u64);

    // Discard loads the file.
    state.agents = "draft".into();
    state.discard(Tab::Agents);
    assert_eq!(state.agents, "mine\n");
}

#[tokio::test]
async fn the_override_and_the_budget_are_named() {
    let service = fake();
    service.set_agents_md(Some("global\n"), Some("wins\n"));
    service.set_project_doc_budget(Some(10));
    let (data, mut state) = loaded(&service).await;
    state.tab = Tab::Agents;
    state.agents = "this is more than ten bytes\n".into();
    let report = render_fit(
        SIZES[0],
        Locale::En,
        egui::Theme::Light,
        &data,
        |ui, cx, out| prompts::show(ui, cx, &mut state, out),
    );
    let all = report.all_text();
    for expected in [
        "/home/user/.codex/AGENTS.override.md exists and has text",
        "more than project_doc_max_bytes (10)",
        "27 of 10 bytes",
        "Discard changes",
    ] {
        assert!(all.contains(expected), "{expected:?} in\n{all}");
    }
}

// ------------------------------------------------------------------- the page

#[tokio::test]
async fn the_page_fits_in_both_languages_and_themes() {
    let service = fake();
    service.set_agents_md(Some(&"line of instructions\n".repeat(200)), None);
    service.set_developer_current(Some(TEXT));
    let (data, state) = loaded(&service).await;
    let view = state.view.clone().unwrap();
    for locale in [Locale::En, Locale::ZhCn] {
        let tr = Tr::new(locale);
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            for size in SIZES {
                for tab in [Tab::Developer, Tab::Agents] {
                    let mut state = State::default();
                    state.tab = tab;
                    state.set_view(view.clone());
                    let report = render_fit(size, locale, theme, &data, |ui, cx, out| {
                        prompts::show(ui, cx, &mut state, out)
                    });
                    let all = report.all_text();
                    assert!(
                        report.fits(),
                        "{tab:?} {locale:?} {size:?} overflows: {} > {}",
                        report.used_bottom,
                        report.rect.max.y
                    );
                    assert!(all.contains(&tr.t(Page::Prompts.title_key())), "{all}");
                    for key in ["prompts_page.tab.developer", "prompts_page.tab.agents"] {
                        assert!(report.whole(&tr.t(key)), "{key} in {all}");
                    }
                    assert!(
                        report.beyond_right().is_empty(),
                        "{:?}",
                        report.beyond_right()
                    );
                }
            }
        }
    }
}
