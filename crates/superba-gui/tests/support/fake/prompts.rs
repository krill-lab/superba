//! Fake service, area "prompts": the developer instructions of a profile
//! (from the fake profile set and the applied profile) and an in-memory
//! global AGENTS.md whose saves check the base hash, refuse blank text, keep
//! the replaced text as a backup and are recorded, like the real service.

use superba_core::prompts::{DEFAULT_PROJECT_DOC_MAX_BYTES, DEVELOPER_INSTRUCTIONS, check_text};
use superba_core::*;

use super::FakeService;

const HOME: &str = "/home/user/.codex";

/// Fake state of the area.
#[derive(Debug, Default)]
pub(super) struct State {
    /// `developer_instructions` in config.toml.
    pub current: Option<String>,
    /// The global AGENTS.md (`None` = absent).
    pub agents: Option<String>,
    /// AGENTS.override.md (`None` = absent).
    pub override_text: Option<String>,
    /// `project_doc_max_bytes` (`None` = Codex's default).
    pub budget: Option<u64>,
    /// Backups, oldest first, with their text.
    pub backups: Vec<(AgentsMdBackup, String)>,
    /// Every save, in order.
    pub saves: Vec<AgentsMdSave>,
}

/// Not a real hash: enough to tell versions apart in tests.
fn sha(text: &str) -> String {
    format!(
        "{:x}-{}",
        text.len(),
        text.bytes().map(u64::from).sum::<u64>()
    )
}

impl FakeService {
    /// Put a global AGENTS.md (and an AGENTS.override.md) in the fake home.
    pub fn set_agents_md(&self, text: Option<&str>, override_text: Option<&str>) {
        let mut s = self.areas.prompts.lock().unwrap();
        s.agents = text.map(str::to_owned);
        s.override_text = override_text.map(str::to_owned);
    }

    /// The fake AGENTS.md now.
    pub fn agents_md_text(&self) -> Option<String> {
        self.areas.prompts.lock().unwrap().agents.clone()
    }

    /// Set `developer_instructions` in the fake config.toml.
    pub fn set_developer_current(&self, text: Option<&str>) {
        self.areas.prompts.lock().unwrap().current = text.map(str::to_owned);
    }

    /// Set `project_doc_max_bytes`.
    pub fn set_project_doc_budget(&self, budget: Option<u64>) {
        self.areas.prompts.lock().unwrap().budget = budget;
    }

    /// Every AGENTS.md save, in order.
    pub fn agents_md_saves(&self) -> Vec<AgentsMdSave> {
        self.areas.prompts.lock().unwrap().saves.clone()
    }

    /// The developer instructions a profile stores.
    pub fn stored_developer(&self, id: &str) -> Option<SettingEntry> {
        self.state()
            .profiles
            .profile(&ProfileId::new(id))
            .and_then(|p| p.codex_settings.get(DEVELOPER_INSTRUCTIONS).cloned())
    }
}

/// Body of `SwitchService::prompts`.
pub(super) async fn prompts(fake: &FakeService, profile: Option<ProfileId>) -> Result<PromptsView> {
    let (set, applied_id) = {
        let s = fake.state();
        (
            s.profiles.clone(),
            s.config.active.as_ref().and_then(|a| a.profile_id.clone()),
        )
    };
    let keyed = |p: &&Profile| !p.is_builtin();
    let picked = match &profile {
        Some(id) => Some(
            set.profile(id)
                .filter(keyed)
                .ok_or_else(|| Error::NotFound {
                    what: id.to_string(),
                })?,
        ),
        None => applied_id
            .as_ref()
            .and_then(|id| set.profile(id))
            .filter(keyed)
            .or_else(|| set.profiles.iter().find(keyed)),
    };
    let s = fake.areas.prompts.lock().unwrap();
    let developer = DeveloperPrompt {
        profile_id: picked.map(|p| p.id.clone()),
        profile_name: picked.map(|p| p.name.clone()),
        applied: picked.is_some_and(|p| Some(&p.id) == applied_id.as_ref()),
        managed: picked.and_then(|p| p.codex_settings.get(DEVELOPER_INSTRUCTIONS).cloned()),
        current: s.current.clone(),
        current_not_text: false,
        config_path: format!("{HOME}/config.toml").into(),
        read_only: picked
            .is_none()
            .then(superba_core::prompts::texts::developer_no_profile),
    };
    let (budget, budget_configured) = match s.budget {
        Some(b) => (b, true),
        None => (DEFAULT_PROJECT_DOC_MAX_BYTES, false),
    };
    let mut backups: Vec<AgentsMdBackup> = s.backups.iter().map(|(b, _)| b.clone()).collect();
    backups.reverse();
    let agents = AgentsMdDoc {
        path: format!("{HOME}/AGENTS.md").into(),
        text: s.agents.clone(),
        sha256: s.agents.as_deref().map(sha),
        size: s.agents.as_ref().map_or(0, |t| t.len() as u64),
        crlf: false,
        link: None,
        override_file: s.override_text.as_ref().map(|t| AgentsOverride {
            path: format!("{HOME}/AGENTS.override.md").into(),
            size: t.len() as u64,
            active: !t.trim().is_empty(),
        }),
        budget,
        budget_configured,
        backups,
        read_only: None,
        read_at: Timestamp::now(),
    };
    Ok(PromptsView { developer, agents })
}

/// Body of `SwitchService::save_agents_md`.
pub(super) async fn save_agents_md(
    fake: &FakeService,
    save: AgentsMdSave,
) -> Result<AgentsMdSaved> {
    let mut s = fake.areas.prompts.lock().unwrap();
    s.saves.push(save.clone());
    if let Some(text) = &save.text {
        check_text(text).map_err(|p| Error::invalid(p.text().render_fallback()))?;
    }
    if s.agents.as_deref().map(sha) != save.base_sha256 {
        return Err(Error::Conflict {
            message: "AGENTS.md changed since it was read".into(),
        });
    }
    let now = Timestamp::now();
    let path: std::path::PathBuf = format!("{HOME}/AGENTS.md").into();
    if s.agents == save.text {
        return Ok(AgentsMdSaved {
            path,
            sha256: save.text.as_deref().map(sha),
            backup: None,
            unchanged: true,
            notes: Vec::new(),
            saved_at: now,
        });
    }
    let backup = s.agents.clone().map(|old| {
        let b = AgentsMdBackup {
            id: format!("fake-agents-{}", s.backups.len() + 1),
            path: path.clone(),
            at: now,
            source: match &save.reason {
                SaveReason::Restore { backup } => BackupSource::BeforeRestore {
                    restored: backup.clone(),
                },
                _ => BackupSource::BeforeEdit,
            },
            size: old.len() as u64,
            sha256: Some(sha(&old)),
        };
        s.backups.push((b.clone(), old));
        b
    });
    s.agents = save.text.clone();
    Ok(AgentsMdSaved {
        path,
        sha256: save.text.as_deref().map(sha),
        backup,
        unchanged: false,
        notes: vec![Notice::info(superba_core::prompts::texts::agents_effect())],
        saved_at: now,
    })
}

/// Body of `SwitchService::agents_md_backup`.
pub(super) async fn agents_md_backup(
    fake: &FakeService,
    id: &str,
) -> Result<AgentsMdBackupContents> {
    let s = fake.areas.prompts.lock().unwrap();
    let (backup, text) = s
        .backups
        .iter()
        .find(|(b, _)| b.id == id)
        .cloned()
        .ok_or_else(|| Error::NotFound {
            what: format!("backup {id}"),
        })?;
    Ok(AgentsMdBackupContents {
        backup,
        text: Some(text),
    })
}
