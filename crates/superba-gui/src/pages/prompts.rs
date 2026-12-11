//! Prompts: what Codex adds to its prompt that Superba edits, in two tabs.
//!
//! - **Developer instructions** (`developer_instructions`): a Codex setting
//!   of a provider, saved like the Settings page saves one (into the
//!   provider's profile, then the switch flow previews and writes
//!   `config.toml` when that provider is applied; otherwise it waits for the
//!   next switch). Clear stores it as removed, so the key is deleted rather
//!   than left empty. The page says when Codex uses them and that the ChatGPT
//!   app sets its own for its threads.
//! - **AGENTS.md**: this computer's global `AGENTS.md` in the Codex home,
//!   saved at once by the service after an encrypted backup
//!   ([`superba_core::SwitchService::save_agents_md`]); Clear deletes the
//!   file after a backup; Backups loads an earlier text into the editor. The
//!   page names `AGENTS.override.md` when Codex reads it instead, compares
//!   the size with `project_doc_max_bytes`, and keeps the text being edited
//!   when the file changed on disk (Save replaces it after a backup, Discard
//!   loads it).
//!
//! Commands: `save` (Ctrl/Cmd+S: the tab shown, or the other one when only
//! it has changes), `developer`, `agents` (open a tab).

use std::sync::Arc;

use egui::text::LayoutJob;
use egui::{Id, TextEdit, Ui, vec2};
use superba_core::prompts::{DEVELOPER_INSTRUCTIONS, PROMPT_MAX_BYTES, check_text, texts};
use superba_core::{
    AgentsMdBackup, AgentsMdBackupContents, AgentsMdSave, AgentsMdSaved, Error, ProfileId,
    PromptsView, Result, SaveReason, SettingEntry, SettingValue, SwitchService,
};

use super::shared::loading::{self, Latest};
use super::shared::providers;
use super::{Action, Cx, Page, PageStatus, callout, page_header};
use crate::design::fonts::{Weight, mono_font};
use crate::design::tokens::{radius, text};
use crate::design::widgets::{
    Badge, Button, Dropdown, Status, Text, UnderlineTab, UnderlineTabs, dialog, dialog_body,
};
use crate::runtime::ReadTask;

/// The longest a read may take before the page stops waiting.
const LOAD_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);
/// Height of the row of buttons under the editor.
const FOOTER: f32 = 40.0;

/// The tab shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    /// `developer_instructions` of a provider.
    #[default]
    Developer,
    /// The global `AGENTS.md`.
    Agents,
}

/// A dialog of the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    /// Remove the developer instructions of the provider?
    ClearDeveloper,
    /// Delete `AGENTS.md`?
    ClearAgents,
    /// The backups of `AGENTS.md`.
    Backups,
}

/// What saving the developer instructions does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AfterSave {
    /// The provider is applied: plan the switch that writes `config.toml`.
    Apply(ProfileId),
    /// Saved only; written when the provider is applied.
    Saved(String),
}

/// Page-local state, kept across navigation.
#[derive(Default)]
pub struct State {
    /// The tab shown.
    pub tab: Tab,
    /// The provider chosen in the picker (`None` = the service's choice:
    /// the applied one, else the last selected or first).
    profile: Option<ProfileId>,
    /// The prompts as last read.
    pub view: Option<PromptsView>,
    load: Latest<Option<ProfileId>, PromptsView>,
    /// When the applied profile was applied, as of the last read (a switch
    /// rewrites `config.toml`: read again).
    loaded_for: Option<superba_core::Timestamp>,
    /// The developer instructions being edited, and as read.
    pub developer: String,
    developer_base: String,
    /// The provider the developer buffer belongs to.
    developer_profile: Option<ProfileId>,
    /// The `AGENTS.md` text being edited, and as read.
    pub agents: String,
    agents_base: String,
    /// sha256 of `AGENTS.md` the next save expects.
    agents_sha: Option<String>,
    /// Why the next `AGENTS.md` save happens (an edit or a restore).
    agents_reason: Option<SaveReason>,
    /// `AGENTS.md` changed on disk while it was being edited.
    pub agents_changed: bool,
    saving_developer: Option<ReadTask<AfterSave>>,
    saving_agents: Option<ReadTask<AgentsMdSaved>>,
    /// The last save of the tab failed.
    pub developer_error: Option<String>,
    /// The last `AGENTS.md` save failed.
    pub agents_error: Option<String>,
    /// The open dialog.
    pub dialog: Option<Dialog>,
    backup_task: Option<ReadTask<AgentsMdBackupContents>>,
    /// The backup loaded into the editor (shown until saved or discarded).
    pub loaded_backup: Option<AgentsMdBackup>,
    /// Reading a backup failed.
    pub backup_error: Option<String>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("prompts::State")
            .field("tab", &self.tab)
            .field("profile", &self.profile)
            .field("developer_dirty", &self.developer_dirty())
            .field("agents_dirty", &self.agents_dirty())
            .field("dialog", &self.dialog)
            .finish_non_exhaustive()
    }
}

/// Store `entry` as the developer instructions of `profile` (the Settings
/// page's save: the profile set, then the profile).
pub async fn save_developer(
    service: Arc<dyn SwitchService>,
    profile: ProfileId,
    entry: SettingEntry,
    applied: bool,
) -> Result<AfterSave> {
    let set = service.profile_set().await?;
    let mut p = set
        .profile(&profile)
        .cloned()
        .ok_or_else(|| Error::NotFound {
            what: profile.to_string(),
        })?;
    if p.is_builtin() {
        return Err(Error::invalid("built-in profiles keep no Codex settings"));
    }
    p.codex_settings.insert(DEVELOPER_INSTRUCTIONS, entry)?;
    let name = p.name.clone();
    service.save_profile(p, None).await?;
    Ok(if applied {
        AfterSave::Apply(profile)
    } else {
        AfterSave::Saved(name)
    })
}

impl State {
    /// The developer instructions differ from what was read.
    pub fn developer_dirty(&self) -> bool {
        self.developer != self.developer_base
    }

    /// The `AGENTS.md` text differs from what was read.
    pub fn agents_dirty(&self) -> bool {
        self.agents != self.agents_base
    }

    /// A read runs.
    pub fn loading(&self) -> bool {
        self.load.loading()
    }

    /// Read the prompts of the chosen provider again.
    pub fn reload(&mut self, cx: &Cx<'_>) {
        self.loaded_for = applied_at(cx);
        let service = cx.service.clone();
        let profile = self.profile.clone();
        let task = crate::runtime::task(async move { service.prompts(profile).await });
        self.load.start(self.profile.clone(), task, LOAD_LIMIT);
    }

    /// Edit the developer instructions of another provider (only while the
    /// buffer holds no changes).
    pub fn select_profile(&mut self, cx: &Cx<'_>, profile: ProfileId) {
        if self.developer_dirty() || self.profile.as_ref() == Some(&profile) {
            return;
        }
        self.profile = Some(profile);
        self.developer_error = None;
        self.reload(cx);
    }

    /// Take a new read: buffers without changes follow it; a buffer with
    /// changes stays (for `AGENTS.md`, the change on disk is named and the
    /// next save replaces it after a backup).
    pub fn set_view(&mut self, view: PromptsView) {
        if !self.developer_dirty() || self.developer_profile != view.developer.profile_id {
            self.developer = view.developer.text().unwrap_or_default().to_owned();
            self.developer_base = self.developer.clone();
            self.developer_profile = view.developer.profile_id.clone();
        }
        if self.profile.is_none() {
            self.profile = view.developer.profile_id.clone();
            self.load.choose(self.profile.clone());
        }
        if self.agents_dirty() {
            if view.agents.sha256 != self.agents_sha {
                self.agents_changed = true;
                self.agents_sha = view.agents.sha256.clone();
            }
        } else {
            self.agents = view.agents.text.clone().unwrap_or_default();
            self.agents_base = self.agents.clone();
            self.agents_sha = view.agents.sha256.clone();
            self.agents_reason = None;
            self.agents_changed = false;
            self.loaded_backup = None;
        }
        self.view = Some(view);
    }

    /// Throw the edits of the tab away.
    pub fn discard(&mut self, tab: Tab) {
        match tab {
            Tab::Developer => {
                self.developer = self.developer_base.clone();
                self.developer_error = None;
            }
            Tab::Agents => {
                if let Some(v) = &self.view {
                    self.agents = v.agents.text.clone().unwrap_or_default();
                    self.agents_sha = v.agents.sha256.clone();
                }
                self.agents_base = self.agents.clone();
                self.agents_reason = None;
                self.agents_changed = false;
                self.agents_error = None;
                self.loaded_backup = None;
            }
        }
    }

    /// Why the developer instructions cannot be saved now (translated).
    pub fn developer_blocked(&self, cx: &Cx<'_>) -> Option<String> {
        let view = self.view.as_ref()?;
        if let Some(why) = &view.developer.read_only {
            return Some(cx.localize(why));
        }
        if cx.busy {
            return Some(cx.tr.t("prompts_page.busy"));
        }
        if self.developer_dirty()
            && let Err(p) = check_text(&self.developer)
        {
            return Some(cx.localize(&p.text()));
        }
        None
    }

    /// Why `AGENTS.md` cannot be saved now (translated).
    pub fn agents_blocked(&self, cx: &Cx<'_>) -> Option<String> {
        let view = self.view.as_ref()?;
        if let Some(why) = &view.agents.read_only {
            return Some(cx.localize(why));
        }
        if cx.busy {
            return Some(cx.tr.t("prompts_page.busy"));
        }
        if self.agents_dirty()
            && let Err(p) = check_text(&self.agents)
        {
            return Some(cx.localize(&p.text()));
        }
        None
    }

    /// Save the developer instructions (`None` = store them as removed).
    pub fn save_developer(&mut self, cx: &Cx<'_>, clear: bool) {
        if self.saving_developer.is_some() {
            return;
        }
        let Some(view) = &self.view else { return };
        let Some(profile) = view.developer.profile_id.clone() else {
            return;
        };
        if view.developer.read_only.is_some() || cx.busy {
            return;
        }
        let entry = if clear {
            SettingEntry::Unset
        } else {
            if !self.developer_dirty() || check_text(&self.developer).is_err() {
                return;
            }
            SettingEntry::Set(SettingValue::String(self.developer.clone()))
        };
        self.developer_error = None;
        self.saving_developer = Some(crate::runtime::task(save_developer(
            cx.service.clone(),
            profile,
            entry,
            view.developer.applied,
        )));
    }

    /// Save `AGENTS.md` (`clear` = delete it).
    pub fn save_agents(&mut self, cx: &Cx<'_>, clear: bool) {
        if self.saving_agents.is_some() {
            return;
        }
        let Some(view) = &self.view else { return };
        if view.agents.read_only.is_some() || cx.busy {
            return;
        }
        let text = if clear {
            None
        } else {
            if !self.agents_dirty() || check_text(&self.agents).is_err() {
                return;
            }
            Some(self.agents.clone())
        };
        self.agents_error = None;
        let save = AgentsMdSave {
            text,
            base_sha256: self.agents_sha.clone(),
            reason: if clear {
                SaveReason::Edit
            } else {
                self.agents_reason.clone().unwrap_or(SaveReason::Edit)
            },
        };
        let service = cx.service.clone();
        self.saving_agents = Some(crate::runtime::task(async move {
            service.save_agents_md(save).await
        }));
    }

    /// Load a backup of `AGENTS.md` into the editor.
    pub fn load_backup(&mut self, cx: &Cx<'_>, id: &str) {
        if self.agents_dirty() || self.backup_task.is_some() {
            return;
        }
        self.backup_error = None;
        let service = cx.service.clone();
        let id = id.to_owned();
        self.backup_task = Some(crate::runtime::task(async move {
            service.agents_md_backup(&id).await
        }));
    }

    /// A save or the backup read runs.
    pub fn working(&self) -> bool {
        self.saving_developer.is_some()
            || self.saving_agents.is_some()
            || self.backup_task.is_some()
    }

    /// Poll the reads and saves; true while any runs.
    pub fn poll(&mut self, cx: &Cx<'_>, out: &mut Vec<Action>) -> bool {
        let stamp = applied_at(cx);
        let profiles_ready = cx.data.profiles.value.is_some() || cx.data.profiles.error.is_some();
        let first = self.view.is_none()
            && !self.load.loading()
            && self.load.failure().is_none()
            && profiles_ready;
        let switched = !cx.busy && stamp.is_some() && stamp != self.loaded_for;
        if (first || switched) && !self.load.loading() {
            self.reload(cx);
        }
        if let Some((_, view)) = self.load.poll() {
            self.set_view(view);
        }
        if let Some(task) = &self.saving_developer
            && let Some(result) = task.poll()
        {
            self.saving_developer = None;
            match result {
                Ok(after) => {
                    self.developer_base = self.developer.clone();
                    out.push(Action::Refresh);
                    match after {
                        AfterSave::Apply(profile) => out.push(Action::Switch {
                            profile,
                            line: None,
                            auth: None,
                        }),
                        AfterSave::Saved(name) => out.push(Action::Toast {
                            status: Status::Ok,
                            text: cx
                                .tr
                                .f("prompts_page.dev.saved_later", &[("provider", &name)]),
                        }),
                    }
                    self.reload(cx);
                }
                Err(e) => self.developer_error = Some(super::error_text(cx.tr, &e)),
            }
        }
        if let Some(task) = &self.saving_agents
            && let Some(result) = task.poll()
        {
            self.saving_agents = None;
            match result {
                Ok(saved) => {
                    let key = if saved.unchanged {
                        "prompts_page.agents.unchanged"
                    } else if saved.sha256.is_none() {
                        "prompts_page.agents.deleted"
                    } else {
                        "prompts_page.agents.saved"
                    };
                    out.push(Action::Toast {
                        status: Status::Ok,
                        text: cx.tr.t(key),
                    });
                    // The editor now holds the file: the next read follows it.
                    self.agents_base = self.agents.clone();
                    if saved.sha256.is_none() {
                        self.agents.clear();
                        self.agents_base.clear();
                    }
                    self.agents_sha = saved.sha256.clone();
                    self.agents_reason = None;
                    self.agents_changed = false;
                    self.loaded_backup = None;
                    self.reload(cx);
                }
                Err(e) => {
                    // Changed on disk since it was read: read it again; the
                    // text being edited stays.
                    if matches!(e, Error::Conflict { .. }) {
                        self.reload(cx);
                    }
                    self.agents_error = Some(super::error_text(cx.tr, &e));
                }
            }
        }
        if let Some(task) = &self.backup_task
            && let Some(result) = task.poll()
        {
            self.backup_task = None;
            match result {
                Ok(contents) => match contents.text {
                    Some(text) if !self.agents_dirty() => {
                        self.agents = text;
                        self.agents_reason = Some(SaveReason::Restore {
                            backup: contents.backup.id.clone(),
                        });
                        self.loaded_backup = Some(contents.backup);
                        self.dialog = None;
                    }
                    Some(_) => {}
                    None => self.backup_error = Some(cx.tr.t("prompts_page.backups.not_text")),
                },
                Err(e) => self.backup_error = Some(super::error_text(cx.tr, &e)),
            }
        }
        self.load.loading() || self.working()
    }
}

/// A time for people to read: `2026-12-12 14:03`.
fn when(t: superba_core::Timestamp) -> String {
    format!(
        "{} {}",
        superba_switch::localtime::local(t).date(),
        super::clock_time(t, false)
    )
}

fn applied_at(cx: &Cx<'_>) -> Option<superba_core::Timestamp> {
    cx.data
        .overview
        .value
        .as_ref()
        .and_then(|o| o.active.as_ref())
        .map(|a| a.applied_at)
}

/// What the page reports to the shell.
pub fn status(state: &State) -> PageStatus {
    PageStatus {
        modal: state.dialog.is_some(),
        pending: usize::from(state.developer_dirty()) + usize::from(state.agents_dirty()),
        ..PageStatus::default()
    }
}

/// Run a page command.
pub fn command(state: &mut State, cx: &Cx<'_>, command: &str, _out: &mut Vec<Action>) {
    match command {
        // The tab shown, or the other one when only that one has changes.
        "save" => match state.tab {
            Tab::Agents if state.agents_dirty() || !state.developer_dirty() => {
                state.save_agents(cx, false);
            }
            Tab::Developer if state.developer_dirty() || !state.agents_dirty() => {
                state.save_developer(cx, false);
            }
            Tab::Agents => state.save_developer(cx, false),
            Tab::Developer => state.save_agents(cx, false),
        },
        "developer" => state.tab = Tab::Developer,
        "agents" => state.tab = Tab::Agents,
        _ => {}
    }
}

/// Draw the page.
pub fn show(ui: &mut Ui, cx: &Cx<'_>, state: &mut State, out: &mut Vec<Action>) {
    if state.poll(cx, out) {
        loading::repaint_soon(ui);
    }
    let reading = state.load.loading();
    page_header(ui, cx, Page::Prompts, |ui| {
        if ui
            .add(
                Button::ghost(cx.tr.t("prompts_page.reload"))
                    .icon(crate::design::icons::Icon::Refresh)
                    .small()
                    .loading(reading),
            )
            .on_hover_text(cx.tr.t("prompts_page.reload_tip"))
            .clicked()
        {
            state.reload(cx);
        }
    });

    let developer_label = cx.tr.t("prompts_page.tab.developer");
    let agents_label = cx.tr.t("prompts_page.tab.agents");
    let unsaved = cx.tr.t("prompts_page.unsaved");
    let tabs = [
        UnderlineTab {
            id: "developer",
            label: &developer_label,
            count: None,
            attention: state.developer_dirty(),
            description: state.developer_dirty().then_some(unsaved.as_str()),
        },
        UnderlineTab {
            id: "agents",
            label: &agents_label,
            count: None,
            attention: state.agents_dirty(),
            description: state.agents_dirty().then_some(unsaved.as_str()),
        },
    ];
    let mut selected = match state.tab {
        Tab::Developer => 0,
        Tab::Agents => 1,
    };
    let tabs_label = cx.tr.t("prompts_page.tabs");
    UnderlineTabs {
        items: &tabs,
        label: &tabs_label,
    }
    .show(ui, &mut selected);
    state.tab = if selected == 0 {
        Tab::Developer
    } else {
        Tab::Agents
    };
    ui.add_space(8.0);

    if state.view.is_none() {
        if let Some(failure) = state.load.failure() {
            let text = cx
                .tr
                .f("prompts_page.load_failed", &[("error", &failure.text(cx))]);
            callout(ui, cx, Status::Error, &text);
            if ui
                .add(Button::new(cx.tr.t("prompts_page.retry")).small())
                .clicked()
            {
                state.reload(cx);
            }
        } else {
            loading::spinner_row(ui, cx, &cx.tr.t("prompts_page.loading"));
        }
        return;
    }
    match state.tab {
        Tab::Developer => developer_tab(ui, cx, state, out),
        Tab::Agents => agents_tab(ui, cx, state),
    }
    dialogs(ui, cx, state);
}

fn wrap(ui: &mut Ui, text: egui::RichText) {
    ui.add(egui::Label::new(text).wrap());
}

fn developer_tab(ui: &mut Ui, cx: &Cx<'_>, state: &mut State, out: &mut Vec<Action>) {
    let Some(view) = state.view.clone() else {
        return;
    };
    let d = &view.developer;
    let name = d.profile_name.clone().unwrap_or_default();
    ui.horizontal(|ui| {
        provider_picker(ui, cx, state);
        if d.profile_id.is_some() {
            let (key, status) = if d.applied {
                ("prompts_page.applied", Status::Ok)
            } else {
                ("prompts_page.not_applied", Status::Idle)
            };
            ui.add(Badge::new(cx.tr.t(key)).status(status));
        }
    });
    ui.add_space(4.0);
    wrap(
        ui,
        Text::small(cx.localize(&texts::developer_effect()), cx.pal),
    );
    wrap(ui, Text::caption(cx.tr.t("prompts_page.dev.reach"), cx.pal));
    ui.add_space(4.0);
    if let Some(why) = &d.read_only {
        callout(ui, cx, Status::Warn, &cx.localize(why));
    } else if d.waiting() {
        ui.horizontal(|ui| {
            let w = ui.available_width() - 140.0;
            ui.allocate_ui(vec2(w.max(120.0), 0.0), |ui| {
                callout(
                    ui,
                    cx,
                    Status::Warn,
                    &cx.tr.f("prompts_page.dev.waiting", &[("provider", &name)]),
                );
            });
            if let Some(id) = &d.profile_id
                && ui
                    .add(
                        Button::new(cx.tr.t("prompts_page.dev.apply_now"))
                            .small()
                            .enabled(!cx.busy && !state.developer_dirty()),
                    )
                    .clicked()
            {
                out.push(Action::Switch {
                    profile: id.clone(),
                    line: None,
                    auth: None,
                });
            }
        });
    } else {
        let note = match (&d.managed, &d.current) {
            (Some(SettingEntry::Unset), _) => {
                Some(cx.tr.f("prompts_page.dev.removed", &[("provider", &name)]))
            }
            (None, Some(_)) => Some(
                cx.tr
                    .f("prompts_page.dev.not_managed", &[("provider", &name)]),
            ),
            (Some(_), _) if !d.applied => {
                Some(cx.tr.f("prompts_page.dev.later", &[("provider", &name)]))
            }
            _ => None,
        };
        if let Some(note) = note {
            callout(ui, cx, Status::Idle, &note);
        }
    }
    if d.current_not_text {
        callout(ui, cx, Status::Warn, &cx.tr.t("prompts_page.dev.not_text"));
    }
    if let Some(e) = &state.developer_error {
        callout(ui, cx, Status::Error, e);
    }
    let blocked = state.developer_blocked(cx);
    let read_only = d.read_only.is_some();
    let editor_h = (ui.available_height() - FOOTER).max(80.0);
    editor(
        ui,
        cx,
        "prompts-developer",
        &cx.tr.t("prompts_page.tab.developer"),
        &mut state.developer,
        read_only,
        editor_h,
    );
    // Footer: the size, then the buttons.
    let dirty = state.developer_dirty();
    let saving = state.saving_developer.is_some();
    let can_clear = !read_only
        && !dirty
        && matches!(
            (&d.managed, &d.current),
            (Some(SettingEntry::Set(_)), _) | (None, Some(_))
        );
    ui.horizontal(|ui| {
        let size = state.developer.len();
        ui.label(Text::caption(
            cx.tr.f(
                "prompts_page.dev.size",
                &[("size", &size), ("max", &(PROMPT_MAX_BYTES / 1024))],
            ),
            cx.pal,
        ));
        if dirty && let Some(why) = &blocked {
            ui.label(Text::caption(why, cx.pal).color(cx.pal.status(Status::Warn)));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let save_key = if d.applied {
                "prompts_page.save_apply"
            } else {
                "prompts_page.save"
            };
            let save = ui
                .add(
                    Button::primary(cx.tr.t(save_key))
                        .small()
                        .loading(saving)
                        .enabled(dirty && blocked.is_none() && !saving),
                )
                .on_hover_text(cx.tr.t(if d.applied {
                    "prompts_page.save_apply_tip"
                } else {
                    "prompts_page.save_tip"
                }));
            if save.clicked() {
                state.save_developer(cx, false);
            }
            if ui
                .add(
                    Button::ghost(cx.tr.t("prompts_page.discard"))
                        .small()
                        .enabled(dirty && !saving),
                )
                .clicked()
            {
                state.discard(Tab::Developer);
            }
            let clear = ui
                .add(
                    Button::ghost(cx.tr.t("prompts_page.clear"))
                        .small()
                        .enabled(can_clear && !saving && !cx.busy),
                )
                .on_hover_text(cx.tr.t("prompts_page.dev.clear_tip"));
            let clear = if dirty {
                clear.on_disabled_hover_text(cx.tr.t("prompts_page.locked"))
            } else {
                clear
            };
            if clear.clicked() {
                state.dialog = Some(Dialog::ClearDeveloper);
            }
        });
    });
}

fn provider_picker(ui: &mut Ui, cx: &Cx<'_>, state: &mut State) {
    let list: Vec<providers::Provider> = providers::with_profiles(cx.data)
        .into_iter()
        .filter(|p| p.kind != providers::ProviderKind::Official)
        .collect();
    let current = state
        .view
        .as_ref()
        .and_then(|v| v.developer.profile_id.clone())
        .or_else(|| state.profile.clone());
    let label = |p: &providers::Provider| {
        let name = p
            .profile
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_default();
        if p.applied {
            cx.tr.f("prompts_page.provider_applied", &[("name", &name)])
        } else {
            name
        }
    };
    let selected = list
        .iter()
        .find(|p| p.profile_id() == current.as_ref())
        .map(label)
        .unwrap_or_else(|| cx.tr.t("prompts_page.no_provider"));
    let mut chosen = None;
    let locked = state.developer_dirty();
    ui.add_enabled_ui(list.len() > 1 && !locked, |ui| {
        let response = Dropdown::new("prompts-provider")
            .label(cx.tr.t("prompts_page.provider"))
            .selected_text(selected)
            .width(180.0)
            .loading(state.load.loading())
            .show_ui(ui, |ui| {
                for p in &list {
                    let Some(id) = p.profile_id() else { continue };
                    let on = current.as_ref() == Some(id);
                    if ui.selectable_label(on, label(p)).clicked() && !on {
                        chosen = Some(id.clone());
                    }
                }
            })
            .response;
        if locked {
            response.on_disabled_hover_text(cx.tr.t("prompts_page.locked"));
        }
    });
    if let Some(id) = chosen {
        state.select_profile(cx, id);
    }
}

fn agents_tab(ui: &mut Ui, cx: &Cx<'_>, state: &mut State) {
    let Some(view) = state.view.clone() else {
        return;
    };
    let a = &view.agents;
    let path = superba_core::paths::display_path(&a.path);
    ui.horizontal(|ui| {
        ui.label(Text::mono(&path, cx.pal));
        if a.link.is_some() {
            ui.add(Badge::new(cx.tr.t("prompts_page.agents.link")).status(Status::Warn));
        }
    });
    ui.add_space(4.0);
    wrap(
        ui,
        Text::small(cx.localize(&texts::agents_effect()), cx.pal),
    );
    wrap(
        ui,
        Text::caption(cx.tr.t("prompts_page.agents.local"), cx.pal),
    );
    ui.add_space(4.0);
    if let Some(why) = &a.read_only {
        callout(ui, cx, Status::Warn, &cx.localize(why));
    }
    match &a.override_file {
        Some(o) if o.active => callout(
            ui,
            cx,
            Status::Warn,
            &cx.localize(&texts::overridden(&superba_core::paths::display_path(
                &o.path,
            ))),
        ),
        Some(o) => callout(
            ui,
            cx,
            Status::Idle,
            &cx.tr.f(
                "prompts_page.agents.override_blank",
                &[("path", &superba_core::paths::display_path(&o.path))],
            ),
        ),
        None => {}
    }
    if !a.exists() && a.read_only.is_none() && !state.agents_dirty() {
        callout(
            ui,
            cx,
            Status::Idle,
            &cx.tr.t("prompts_page.agents.missing"),
        );
    }
    if state.agents_changed {
        callout(
            ui,
            cx,
            Status::Warn,
            &cx.tr.t("prompts_page.agents.changed"),
        );
    }
    if let Some(b) = &state.loaded_backup {
        callout(
            ui,
            cx,
            Status::Idle,
            &cx.tr
                .f("prompts_page.backups.loaded", &[("time", &when(b.at))]),
        );
    }
    if let Some(e) = &state.agents_error {
        callout(ui, cx, Status::Error, e);
    }
    // The size Codex counts (trimmed), against its budget.
    let counted = state.agents.trim().len() as u64;
    if a.budget > 0 && counted > a.budget {
        callout(
            ui,
            cx,
            Status::Warn,
            &cx.localize(&texts::over_budget(counted, a.budget)),
        );
    }
    let blocked = state.agents_blocked(cx);
    let read_only = a.read_only.is_some();
    let editor_h = (ui.available_height() - FOOTER).max(80.0);
    editor(
        ui,
        cx,
        "prompts-agents",
        &cx.tr.t("prompts_page.tab.agents"),
        &mut state.agents,
        read_only,
        editor_h,
    );
    let dirty = state.agents_dirty();
    let saving = state.saving_agents.is_some();
    ui.horizontal(|ui| {
        let size = if a.budget > 0 {
            cx.tr.f(
                "prompts_page.agents.size",
                &[("size", &counted), ("budget", &a.budget)],
            )
        } else {
            cx.tr
                .f("prompts_page.agents.size_no_budget", &[("size", &counted)])
        };
        ui.label(Text::caption(size, cx.pal))
            .on_hover_text(cx.tr.t("prompts_page.agents.size_tip"));
        if dirty && let Some(why) = &blocked {
            ui.label(Text::caption(why, cx.pal).color(cx.pal.status(Status::Warn)));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(
                    Button::primary(cx.tr.t("prompts_page.save"))
                        .small()
                        .loading(saving)
                        .enabled(dirty && blocked.is_none() && !saving),
                )
                .on_hover_text(cx.tr.t("prompts_page.agents.save_tip"))
                .clicked()
            {
                state.save_agents(cx, false);
            }
            if ui
                .add(
                    Button::ghost(cx.tr.t("prompts_page.discard"))
                        .small()
                        .enabled(dirty && !saving),
                )
                .clicked()
            {
                state.discard(Tab::Agents);
            }
            let clear = ui.add(
                Button::ghost(cx.tr.t("prompts_page.clear"))
                    .small()
                    .enabled(a.exists() && !read_only && !dirty && !saving && !cx.busy),
            );
            let clear = if dirty {
                clear.on_disabled_hover_text(cx.tr.t("prompts_page.locked"))
            } else {
                clear
            };
            if clear.clicked() {
                state.dialog = Some(Dialog::ClearAgents);
            }
            if ui
                .add(
                    Button::ghost(
                        cx.tr
                            .f("prompts_page.backups_button", &[("n", &a.backups.len())]),
                    )
                    .small()
                    .enabled(!a.backups.is_empty()),
                )
                .clicked()
            {
                state.backup_error = None;
                state.dialog = Some(Dialog::Backups);
            }
        });
    });
}

/// A multi-line monospace editor of `height` points that wraps.
fn editor(
    ui: &mut Ui,
    cx: &Cx<'_>,
    id: &str,
    name: &str,
    buffer: &mut String,
    read_only: bool,
    height: f32,
) {
    let color = cx.pal.text;
    let mono = mono_font(text::SMALL, Weight::Regular);
    let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap_width: f32| {
        let mut job = LayoutJob::simple(buf.as_str().to_owned(), mono.clone(), color, wrap_width);
        job.keep_trailing_whitespace = true;
        ui.fonts_mut(|f| f.layout_job(job))
    };
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, cx.pal.border))
        .corner_radius(radius::CONTROL)
        .inner_margin(egui::Margin::same(4))
        .show(ui, |ui| {
            let inner = (height - 10.0).max(60.0);
            egui::ScrollArea::vertical()
                .id_salt(id)
                .max_height(inner)
                .min_scrolled_height(inner)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let w = ui.available_width();
                    let rows = (inner / 18.0) as usize;
                    if read_only {
                        let mut view: &str = buffer.as_str();
                        ui.add(
                            TextEdit::multiline(&mut view)
                                .id(Id::unique(id))
                                .layouter(&mut layouter)
                                .desired_width(w)
                                .desired_rows(rows)
                                .frame(egui::Frame::NONE),
                        )
                        .accessible_name(name);
                    } else {
                        ui.add(
                            TextEdit::multiline(buffer)
                                .id(Id::unique(id))
                                .layouter(&mut layouter)
                                .desired_width(w)
                                .desired_rows(rows)
                                .lock_focus(true)
                                .hint_text(cx.tr.t("prompts_page.hint"))
                                .frame(egui::Frame::NONE),
                        )
                        .accessible_name(name);
                    }
                });
        });
}

fn dialogs(ui: &mut Ui, cx: &Cx<'_>, state: &mut State) {
    let Some(which) = state.dialog.clone() else {
        return;
    };
    let Some(view) = state.view.clone() else {
        state.dialog = None;
        return;
    };
    let close = match which {
        Dialog::ClearDeveloper => {
            let name = view.developer.profile_name.clone().unwrap_or_default();
            let body_key = if view.developer.applied {
                "prompts_page.clear_dev.body_applied"
            } else {
                "prompts_page.clear_dev.body_later"
            };
            let r = dialog(
                ui.ctx(),
                Id::unique("prompts-clear-developer"),
                460.0,
                |ui| {
                    ui.label(Text::h2(cx.tr.t("prompts_page.clear_dev.title"), cx.pal));
                    dialog_body(ui, |ui| {
                        wrap(
                            ui,
                            Text::body(cx.tr.f(body_key, &[("provider", &name)]), cx.pal),
                        );
                    });
                    let mut confirmed = false;
                    let mut cancel = false;
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            confirmed = ui
                                .add(Button::danger(cx.tr.t("prompts_page.clear_dev.confirm")))
                                .clicked();
                            cancel = ui
                                .add(Button::ghost(cx.tr.t("prompts_page.cancel")))
                                .clicked();
                        });
                    });
                    (confirmed, cancel)
                },
            );
            let (confirmed, cancel) = r.inner;
            if confirmed {
                state.save_developer(cx, true);
            }
            confirmed || cancel || r.should_close()
        }
        Dialog::ClearAgents => {
            let path = superba_core::paths::display_path(&view.agents.path);
            let r = dialog(ui.ctx(), Id::unique("prompts-clear-agents"), 460.0, |ui| {
                ui.label(Text::h2(cx.tr.t("prompts_page.clear_agents.title"), cx.pal));
                dialog_body(ui, |ui| {
                    wrap(
                        ui,
                        Text::body(
                            cx.tr
                                .f("prompts_page.clear_agents.body", &[("path", &path)]),
                            cx.pal,
                        ),
                    );
                });
                let mut confirmed = false;
                let mut cancel = false;
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        confirmed = ui
                            .add(Button::danger(cx.tr.t("prompts_page.clear_agents.confirm")))
                            .clicked();
                        cancel = ui
                            .add(Button::ghost(cx.tr.t("prompts_page.cancel")))
                            .clicked();
                    });
                });
                (confirmed, cancel)
            });
            let (confirmed, cancel) = r.inner;
            if confirmed {
                state.save_agents(cx, true);
            }
            confirmed || cancel || r.should_close()
        }
        Dialog::Backups => {
            let dirty = state.agents_dirty();
            let mut load = None;
            let r = dialog(ui.ctx(), Id::unique("prompts-backups"), 560.0, |ui| {
                ui.label(Text::h2(cx.tr.t("prompts_page.backups.title"), cx.pal));
                wrap(
                    ui,
                    Text::small(cx.tr.t("prompts_page.backups.body"), cx.pal),
                );
                if dirty {
                    callout(ui, cx, Status::Warn, &cx.tr.t("prompts_page.locked"));
                }
                if let Some(e) = &state.backup_error {
                    callout(ui, cx, Status::Error, e);
                }
                dialog_body(ui, |ui| {
                    if view.agents.backups.is_empty() {
                        ui.label(Text::muted(cx.tr.t("prompts_page.backups.empty"), cx.pal));
                    }
                    for b in &view.agents.backups {
                        ui.horizontal(|ui| {
                            ui.label(Text::small(when(b.at), cx.pal));
                            ui.label(Text::caption(cx.localize(&b.source.text()), cx.pal));
                            ui.label(Text::caption(
                                cx.tr.f("prompts_page.backups.size", &[("size", &b.size)]),
                                cx.pal,
                            ));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(
                                            Button::new(cx.tr.t("prompts_page.backups.load"))
                                                .small()
                                                .loading(state.backup_task.is_some())
                                                .enabled(!dirty && state.backup_task.is_none()),
                                        )
                                        .clicked()
                                    {
                                        load = Some(b.id.clone());
                                    }
                                },
                            );
                        });
                    }
                });
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(Button::ghost(cx.tr.t("prompts_page.backups.close")))
                            .clicked()
                    })
                    .inner
                })
                .inner
            });
            if let Some(id) = load {
                state.load_backup(cx, &id);
            }
            r.inner || r.should_close()
        }
    };
    if close {
        state.dialog = None;
    }
}
