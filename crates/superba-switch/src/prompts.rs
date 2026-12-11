//! The prompts Superba edits through the service ([`superba_core::prompts`]):
//! the developer instructions of a profile next to `config.toml`'s value, and
//! this computer's global `AGENTS.md`.
//!
//! - **Read** ([`superba_core::SwitchService::prompts`]): the profile an edit
//!   of `developer_instructions` goes to (the same choice as the settings
//!   page), what it manages and whether it is applied, the value in
//!   `config.toml`; and `AGENTS.md` with `AGENTS.override.md`, the budget and
//!   the backups. Developer instructions are written like any other Codex
//!   setting: [`superba_core::SwitchService::edit_settings`] stores them in
//!   the profile and the next switch to it writes them (its pre-image backups,
//!   the hosts that follow, the original back when the profile stops managing
//!   the key).
//! - **Save** ([`superba_core::SwitchService::save_agents_md`]): under
//!   `state.lock` (never in the middle of a switch), refused for an elevated
//!   process; `superba_config::prompts::write_agents_md` checks, backs up and
//!   writes. `AGENTS.md` is this computer's only: remote hosts and WSL
//!   distributions keep their own.

use superba_config::codex_files::EditorStore;
use superba_config::prompts::{AgentsMdWrite, editor_text, read_agents_md, write_agents_md};
use superba_config::settings::read_config_values;
use superba_core::prompts::{DEVELOPER_INSTRUCTIONS, texts};
use superba_core::{
    AgentsMdBackupContents, AgentsMdDoc, AgentsMdSave, AgentsMdSaved, BackupSource,
    DeveloperPrompt, Error, Notice, ProfileId, PromptsView, Result, SaveReason, SettingValue,
};

use crate::Switcher;
use crate::journal::StateLock;
use crate::settings::pick_profile;

impl Switcher {
    fn prompts_store(&self) -> EditorStore {
        EditorStore::new(self.deps.ctx.clone())
    }

    /// [`superba_core::SwitchService::prompts`].
    pub(crate) async fn prompts_impl(&self, profile: Option<ProfileId>) -> Result<PromptsView> {
        let d = &self.deps;
        let home = d.ctx.codex_home();
        let state = d.config.read_state(&home).await.ok();
        let set = match d.profiles.load().await {
            Ok(set) => Some(set),
            Err(e) if profile.is_some() => return Err(e),
            Err(_) => None,
        };
        let picked = match set
            .as_ref()
            .map(|set| pick_profile(set, profile.as_ref(), state.as_ref()))
        {
            Some(Ok(p)) => Some(p),
            // A profile asked for by name must exist and hold settings.
            Some(Err(e)) if profile.is_some() => return Err(e),
            _ => None,
        };
        let applied_id = state
            .as_ref()
            .and_then(|s| s.active.as_ref())
            .and_then(|a| a.profile_id.clone());
        let bytes = tokio::fs::read(home.config_toml()).await.ok();
        let current = read_config_values(bytes.as_deref())
            .ok()
            .and_then(|values| values.get(DEVELOPER_INSTRUCTIONS).cloned());
        let developer = DeveloperPrompt {
            profile_id: picked.map(|p| p.id.clone()),
            profile_name: picked.map(|p| p.name.clone()),
            applied: picked.is_some_and(|p| Some(&p.id) == applied_id.as_ref()),
            managed: picked.and_then(|p| p.codex_settings.get(DEVELOPER_INSTRUCTIONS).cloned()),
            current_not_text: current
                .as_ref()
                .is_some_and(|v| !matches!(v, SettingValue::String(_))),
            current: match current {
                Some(SettingValue::String(s)) => Some(s),
                _ => None,
            },
            config_path: home.config_toml(),
            read_only: picked.is_none().then(texts::developer_no_profile),
        };

        let store = self.prompts_store();
        let now = d.clock.now();
        let agents = tokio::task::spawn_blocking(move || {
            let read = read_agents_md(&home, bytes.as_deref());
            let backups = store.agents_backups(&read.path).unwrap_or_default();
            AgentsMdDoc {
                path: read.path,
                text: read.text,
                sha256: read.sha256,
                size: read.size,
                crlf: read.crlf,
                link: read.link,
                override_file: read.override_file,
                budget: read.budget,
                budget_configured: read.budget_configured,
                backups,
                read_only: read.read_only,
                read_at: now,
            }
        })
        .await
        .map_err(|e| Error::other(format!("AGENTS.md task: {e}")))?;
        Ok(PromptsView { developer, agents })
    }

    /// [`superba_core::SwitchService::save_agents_md`].
    pub(crate) async fn save_agents_md_impl(&self, save: AgentsMdSave) -> Result<AgentsMdSaved> {
        self.refuse_elevated()?;
        let d = &self.deps;
        let _lock = StateLock::acquire(&d.ctx.data_dir)?;
        let home = d.ctx.codex_home();
        let store = self.prompts_store();
        let now = d.clock.now();
        let source = match &save.reason {
            SaveReason::Restore { backup } => BackupSource::BeforeRestore {
                restored: backup.clone(),
            },
            _ => BackupSource::BeforeEdit,
        };
        let deleting = save.text.is_none();
        let written = {
            let home = home.clone();
            tokio::task::spawn_blocking(move || {
                write_agents_md(
                    &home,
                    &store,
                    AgentsMdWrite {
                        text: save.text.as_deref(),
                        expected: save.base_sha256.as_deref(),
                        source,
                        at: now,
                    },
                )
            })
            .await
            .map_err(|e| Error::other(format!("AGENTS.md task: {e}")))??
        };
        tracing::info!(
            deleted = deleting,
            unchanged = written.unchanged,
            backup = written.backup.as_ref().map(|b| b.id.as_str()),
            "saved the global AGENTS.md"
        );
        let mut notes = Vec::new();
        if !written.unchanged {
            notes.push(Notice::info(texts::agents_effect()));
        }
        let override_path = home.agents_override_md();
        if !deleting
            && std::fs::read(&override_path)
                .is_ok_and(|b| !String::from_utf8_lossy(&b).trim().is_empty())
        {
            notes.push(Notice::warning(texts::overridden(
                &override_path.to_string_lossy(),
            )));
        }
        Ok(AgentsMdSaved {
            path: written.path,
            sha256: written.sha256,
            backup: written.backup,
            unchanged: written.unchanged,
            notes,
            saved_at: now,
        })
    }

    /// [`superba_core::SwitchService::agents_md_backup`].
    pub(crate) async fn agents_md_backup_impl(&self, id: &str) -> Result<AgentsMdBackupContents> {
        let store = self.prompts_store();
        let id = id.to_owned();
        let (backup, contents) = tokio::task::spawn_blocking(move || store.agents_backup_read(&id))
            .await
            .map_err(|e| Error::other(format!("backup task: {e}")))??;
        Ok(AgentsMdBackupContents {
            backup,
            text: editor_text(contents.expose()).map(|(t, _)| t),
        })
    }
}
