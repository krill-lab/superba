//! What Codex adds to its prompt that Superba edits: the developer instructions
//! and the global `AGENTS.md`. Codex's own base prompt (`instructions`,
//! `model_instructions_file`) is never touched.
//!
//! - **Developer instructions** are `developer_instructions` in `config.toml`:
//!   Codex sends them as a `developer` message after its system prompt, taken
//!   when a conversation starts. A client may send its own for a conversation
//!   (`thread/start`'s `developerInstructions`), and Codex then uses those
//!   instead: the ChatGPT desktop app always does. It is an ordinary Codex
//!   setting, so a key-based profile manages it ([`crate::SettingEntry`]):
//!   edited with [`crate::SwitchService::edit_settings`] and written by the next
//!   switch to that profile with the switch's backups, on this computer and on
//!   the hosts that follow it; a profile that stops managing it gives the value
//!   from before Superba back.
//! - **The global AGENTS.md** is `<CODEX_HOME>/AGENTS.md` of this computer.
//!   Codex reads `AGENTS.override.md` instead when that file has any text,
//!   trims the text, ignores a blank file, and reads it again before every
//!   request, so open conversations use a change from their next message.
//!   The global file is never cut short; Codex only warns when all the
//!   instructions together pass `project_doc_max_bytes` (32 KiB by default,
//!   the budget of the project files). [`crate::SwitchService::prompts`] reads
//!   it with the override and the budget; [`crate::SwitchService::save_agents_md`]
//!   writes or deletes it after an encrypted backup, never through a symbolic
//!   link.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::codex_files::{BackupSource, SaveReason};
use crate::i18n::{LocalizedText, Notice};
use crate::ids::ProfileId;
use crate::settings::SettingEntry;
use crate::time::Timestamp;

/// The `config.toml` key of the developer instructions.
pub const DEVELOPER_INSTRUCTIONS: &str = "developer_instructions";
/// The global instructions file in the Codex home.
pub const AGENTS_MD: &str = "AGENTS.md";
/// The file Codex reads instead of [`AGENTS_MD`] when it has text.
pub const AGENTS_OVERRIDE_MD: &str = "AGENTS.override.md";
/// The `config.toml` key of Codex's instruction budget.
pub const PROJECT_DOC_MAX_BYTES: &str = "project_doc_max_bytes";
/// Codex's default `project_doc_max_bytes` (32 KiB).
pub const DEFAULT_PROJECT_DOC_MAX_BYTES: u64 = 32 * 1024;
/// The longest text Superba writes as a prompt (256 KiB): eight times Codex's
/// budget, far beyond any useful prompt, and short enough that a paste by
/// mistake is refused instead of being sent with every request.
pub const PROMPT_MAX_BYTES: usize = 256 * 1024;

/// Which prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptKind {
    /// `developer_instructions` in `config.toml`.
    Developer,
    /// The global `AGENTS.md`.
    Agents,
}

impl PromptKind {
    /// The short name used on the command line (`developer`, `agents`).
    pub fn short_name(self) -> &'static str {
        match self {
            PromptKind::Developer => "developer",
            PromptKind::Agents => "agents",
        }
    }

    /// Parse `developer` / `developer_instructions` / `agents` / `AGENTS.md`.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "developer" | "developer_instructions" | "dev" => Some(PromptKind::Developer),
            "agents" | "agents.md" | "agents-md" => Some(PromptKind::Agents),
            _ => None,
        }
    }
}

/// Why a text cannot be saved as a prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PromptProblem {
    /// Only white space: Codex would ignore it; clearing removes it instead.
    Blank,
    /// Longer than [`PROMPT_MAX_BYTES`].
    TooLarge {
        /// Its size in bytes.
        size: usize,
    },
}

impl PromptProblem {
    /// What is wrong, for a message.
    pub fn text(self) -> LocalizedText {
        match self {
            PromptProblem::Blank => LocalizedText::new(
                "prompts.problem.blank",
                "The text is empty. Clear it instead: Superba then removes it rather than saving an empty value.",
            ),
            PromptProblem::TooLarge { size } => LocalizedText::new(
                "prompts.problem.too_large",
                "The text has {size} bytes; Superba saves prompts of at most {max} bytes.",
            )
            .arg("size", size)
            .arg("max", PROMPT_MAX_BYTES),
        }
    }
}

/// Check a text before it is saved as a prompt (the same check in the GUI,
/// `spb` and the service).
pub fn check_text(text: &str) -> std::result::Result<(), PromptProblem> {
    if text.trim().is_empty() {
        return Err(PromptProblem::Blank);
    }
    if text.len() > PROMPT_MAX_BYTES {
        return Err(PromptProblem::TooLarge { size: text.len() });
    }
    Ok(())
}

/// The developer instructions of one profile, with what `config.toml` holds
/// now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeveloperPrompt {
    /// The profile an edit goes to: the one asked for, else the key-based
    /// profile applied on this computer, else the last selected or first
    /// key-based one (`None` = there is none).
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    /// Its name.
    #[serde(default)]
    pub profile_name: Option<String>,
    /// That profile is applied on this computer: a saved change is written by
    /// re-applying it.
    #[serde(default)]
    pub applied: bool,
    /// What the profile manages (`None` = it does not manage the key, so the
    /// value from before Superba stays; [`SettingEntry::Unset`] = it removes
    /// the key).
    #[serde(default)]
    pub managed: Option<SettingEntry>,
    /// The value in this computer's `config.toml` now (`None` = absent).
    #[serde(default)]
    pub current: Option<String>,
    /// `config.toml` holds the key with a value that is not a string.
    #[serde(default)]
    pub current_not_text: bool,
    /// `config.toml` of this computer.
    pub config_path: PathBuf,
    /// Why it cannot be edited (no key-based profile); `None` = it can be.
    #[serde(default)]
    pub read_only: Option<LocalizedText>,
}

impl DeveloperPrompt {
    /// The text the profile writes (`None` = none: not managed and absent,
    /// or removed), falling back to `config.toml`'s value when the profile
    /// does not manage the key.
    pub fn text(&self) -> Option<&str> {
        match &self.managed {
            Some(SettingEntry::Set(crate::SettingValue::String(s))) => Some(s),
            Some(_) => None,
            None => self.current.as_deref(),
        }
    }

    /// The profile manages the key with a value `config.toml` does not hold
    /// yet (saved, not written: the profile is applied again to write it).
    pub fn waiting(&self) -> bool {
        let wanted = match &self.managed {
            None => return false,
            Some(SettingEntry::Unset) => None,
            Some(SettingEntry::Set(crate::SettingValue::String(s))) => Some(s.as_str()),
            Some(_) => return false,
        };
        self.applied && wanted != self.current.as_deref()
    }
}

/// `AGENTS.override.md` in the Codex home.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsOverride {
    /// Its path.
    pub path: PathBuf,
    /// Its size in bytes.
    pub size: u64,
    /// It has text other than white space, so Codex reads it instead of
    /// `AGENTS.md` (a blank one is skipped).
    pub active: bool,
}

/// The global `AGENTS.md` of this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsMdDoc {
    /// `<CODEX_HOME>/AGENTS.md`.
    pub path: PathBuf,
    /// Its text with `\n` line breaks and without a byte order mark (`None` =
    /// absent or not readable as text, see [`AgentsMdDoc::read_only`]).
    #[serde(default)]
    pub text: Option<String>,
    /// sha256 of the bytes (`None` = absent): a save refuses to replace a
    /// file that changed since.
    #[serde(default)]
    pub sha256: Option<String>,
    /// Size in bytes on disk (0 = absent).
    #[serde(default)]
    pub size: u64,
    /// The file uses CRLF line breaks (a save keeps them).
    #[serde(default)]
    pub crlf: bool,
    /// `AGENTS.md` is a symbolic link to this path: Superba reads it like
    /// Codex does but never writes through it.
    #[serde(default)]
    pub link: Option<PathBuf>,
    /// `AGENTS.override.md`, when it exists.
    #[serde(default)]
    pub override_file: Option<AgentsOverride>,
    /// `project_doc_max_bytes` of `config.toml`, else Codex's default (0 =
    /// Codex checks no budget).
    pub budget: u64,
    /// The budget comes from `config.toml`.
    #[serde(default)]
    pub budget_configured: bool,
    /// The backups Superba took before replacing or deleting the file, newest
    /// first.
    #[serde(default)]
    pub backups: Vec<AgentsMdBackup>,
    /// Why it cannot be saved now (a link, not a file, not UTF-8 text,
    /// larger than Superba edits); `None` = it can be.
    #[serde(default)]
    pub read_only: Option<LocalizedText>,
    /// When it was read.
    pub read_at: Timestamp,
}

impl AgentsMdDoc {
    /// The file exists.
    pub fn exists(&self) -> bool {
        self.sha256.is_some()
    }

    /// The bytes Codex counts against the budget (it trims the text).
    pub fn counted_bytes(&self) -> u64 {
        self.text.as_deref().map_or(0, |t| t.trim().len() as u64)
    }

    /// The text passes the budget (Codex warns then).
    pub fn over_budget(&self) -> bool {
        self.budget > 0 && self.counted_bytes() > self.budget
    }

    /// `AGENTS.override.md` hides this file.
    pub fn overridden(&self) -> bool {
        self.override_file.as_ref().is_some_and(|o| o.active)
    }
}

/// Codex's prompt additions ([`crate::SwitchService::prompts`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptsView {
    /// The developer instructions.
    pub developer: DeveloperPrompt,
    /// The global `AGENTS.md`.
    pub agents: AgentsMdDoc,
}

/// One backup of the global `AGENTS.md` (encrypted under the data directory).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsMdBackup {
    /// Stable id (`spb prompt restore <id>`).
    pub id: String,
    /// The file it was taken of.
    pub path: PathBuf,
    /// When.
    pub at: Timestamp,
    /// Why.
    pub source: BackupSource,
    /// Size in bytes.
    pub size: u64,
    /// sha256 of the backed-up bytes.
    #[serde(default)]
    pub sha256: Option<String>,
}

/// A backup read back ([`crate::SwitchService::agents_md_backup`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsMdBackupContents {
    /// The backup.
    pub backup: AgentsMdBackup,
    /// Its text (`\n` line breaks, no byte order mark; `None` = not UTF-8).
    #[serde(default)]
    pub text: Option<String>,
}

/// A new global `AGENTS.md` ([`crate::SwitchService::save_agents_md`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsMdSave {
    /// The new text (`None` = delete the file). Line breaks follow the file's
    /// (CRLF stays CRLF).
    #[serde(default)]
    pub text: Option<String>,
    /// sha256 of the file when it was read (`None` = it did not exist): a
    /// file that changed since is not replaced ([`crate::Error::Conflict`]).
    #[serde(default)]
    pub base_sha256: Option<String>,
    /// Why.
    pub reason: SaveReason,
}

/// The result of [`crate::SwitchService::save_agents_md`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsMdSaved {
    /// The file.
    pub path: PathBuf,
    /// sha256 of the new file (`None` = deleted).
    #[serde(default)]
    pub sha256: Option<String>,
    /// The backup of the file it replaced or deleted (`None` = there was
    /// none, or nothing changed).
    #[serde(default)]
    pub backup: Option<AgentsMdBackup>,
    /// Nothing changed (the text was already the file's).
    #[serde(default)]
    pub unchanged: bool,
    /// What to know (when Codex uses it, an override that hides it).
    #[serde(default)]
    pub notes: Vec<Notice>,
    /// When.
    pub saved_at: Timestamp,
}

/// Texts shared by the service, the GUI and `spb`.
pub mod texts {
    use super::*;

    /// `AGENTS.md` is a symbolic link.
    pub fn link(target: &str) -> LocalizedText {
        LocalizedText::new(
            "prompts.agents.link",
            "AGENTS.md is a link to {target}. Superba does not write through links: edit that file itself, or replace the link with a file.",
        )
        .arg("target", target)
    }

    /// `AGENTS.md` is a directory or another special file.
    pub fn not_file() -> LocalizedText {
        LocalizedText::new(
            "prompts.agents.not_file",
            "AGENTS.md in the Codex home is not a regular file, so Codex skips it and Superba does not change it.",
        )
    }

    /// `AGENTS.md` is not UTF-8 text.
    pub fn not_utf8() -> LocalizedText {
        LocalizedText::new(
            "prompts.agents.not_utf8",
            "AGENTS.md is not UTF-8 text; Superba does not edit it.",
        )
    }

    /// `AGENTS.md` is larger than Superba edits.
    pub fn too_large(size: u64) -> LocalizedText {
        LocalizedText::new(
            "prompts.agents.too_large",
            "AGENTS.md has {size} bytes, more than Superba edits ({max} bytes).",
        )
        .arg("size", size)
        .arg("max", PROMPT_MAX_BYTES)
    }

    /// `AGENTS.md` could not be read.
    pub fn unreadable(detail: &str) -> LocalizedText {
        LocalizedText::new(
            "prompts.agents.unreadable",
            "AGENTS.md cannot be read: {detail}",
        )
        .arg("detail", detail)
    }

    /// `AGENTS.override.md` hides `AGENTS.md`.
    pub fn overridden(path: &str) -> LocalizedText {
        LocalizedText::new(
            "prompts.agents.overridden",
            "{path} exists and has text, so Codex reads it instead of AGENTS.md: a change to AGENTS.md has no effect until that file is removed or emptied.",
        )
        .arg("path", path)
    }

    /// When a saved `AGENTS.md` is used.
    pub fn agents_effect() -> LocalizedText {
        LocalizedText::new(
            "prompts.agents.effect",
            "Codex reads AGENTS.md again before each request: new and open conversations use it from their next message. ChatGPT does not need a restart.",
        )
    }

    /// The text is over Codex's budget.
    pub fn over_budget(size: u64, budget: u64) -> LocalizedText {
        LocalizedText::new(
            "prompts.agents.over_budget",
            "AGENTS.md has {size} bytes, more than project_doc_max_bytes ({budget}). Codex still sends all of it (that limit only cuts the AGENTS.md files of a project) but warns that the instructions are over it.",
        )
        .arg("size", size)
        .arg("budget", budget)
    }

    /// When Codex uses the developer instructions, and where it does not.
    pub fn developer_effect() -> LocalizedText {
        LocalizedText::new(
            "prompts.developer.effect",
            "Codex adds these instructions as a developer message when a conversation starts: new conversations of the Codex CLI (codex, codex exec) use them, open ones keep what they started with. The ChatGPT desktop app sets its own developer instructions for the threads it starts, which take their place: for the app, use AGENTS.md.",
        )
    }

    /// No key-based profile can hold the developer instructions.
    pub fn developer_no_profile() -> LocalizedText {
        LocalizedText::new(
            "prompts.developer.no_profile",
            "Superba keeps Codex settings with a key-based provider and writes them when it is applied. Add a provider to edit the developer instructions here.",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SettingValue;

    #[test]
    fn kinds_parse_and_name() {
        assert_eq!(PromptKind::parse("developer"), Some(PromptKind::Developer));
        assert_eq!(
            PromptKind::parse("developer_instructions"),
            Some(PromptKind::Developer)
        );
        assert_eq!(PromptKind::parse(" AGENTS.md "), Some(PromptKind::Agents));
        assert_eq!(PromptKind::parse("agents"), Some(PromptKind::Agents));
        assert_eq!(PromptKind::parse("base"), None);
        assert_eq!(PromptKind::Agents.short_name(), "agents");
    }

    #[test]
    fn check_refuses_blank_and_oversized_text() {
        assert_eq!(check_text(" \n\t"), Err(PromptProblem::Blank));
        assert_eq!(check_text("Be brief."), Ok(()));
        let big = "x".repeat(PROMPT_MAX_BYTES + 1);
        assert_eq!(
            check_text(&big),
            Err(PromptProblem::TooLarge {
                size: PROMPT_MAX_BYTES + 1
            })
        );
        assert_eq!(check_text(&big[1..]), Ok(()));
    }

    fn developer(managed: Option<SettingEntry>, current: Option<&str>) -> DeveloperPrompt {
        DeveloperPrompt {
            profile_id: Some(ProfileId::new("krill")),
            profile_name: Some("Krill".into()),
            applied: true,
            managed,
            current: current.map(str::to_owned),
            current_not_text: false,
            config_path: PathBuf::from("/h/.codex/config.toml"),
            read_only: None,
        }
    }

    #[test]
    fn developer_text_and_waiting() {
        let set = |s: &str| Some(SettingEntry::Set(SettingValue::String(s.into())));
        assert_eq!(developer(None, Some("mine")).text(), Some("mine"));
        assert!(!developer(None, Some("mine")).waiting());
        assert_eq!(developer(set("new"), Some("old")).text(), Some("new"));
        assert!(developer(set("new"), Some("old")).waiting());
        assert!(!developer(set("same"), Some("same")).waiting());
        assert_eq!(
            developer(Some(SettingEntry::Unset), Some("old")).text(),
            None
        );
        assert!(developer(Some(SettingEntry::Unset), Some("old")).waiting());
        assert!(!developer(Some(SettingEntry::Unset), None).waiting());
        let mut not_applied = developer(set("new"), Some("old"));
        not_applied.applied = false;
        assert!(!not_applied.waiting());
    }

    #[test]
    fn budget_counts_trimmed_text() {
        let doc = AgentsMdDoc {
            path: PathBuf::from("/h/.codex/AGENTS.md"),
            text: Some("  abc  \n".into()),
            sha256: Some("x".into()),
            size: 8,
            crlf: false,
            link: None,
            override_file: None,
            budget: 2,
            budget_configured: true,
            backups: Vec::new(),
            read_only: None,
            read_at: Timestamp::from_millis(0),
        };
        assert_eq!(doc.counted_bytes(), 3);
        assert!(doc.over_budget());
        assert!(
            !AgentsMdDoc {
                budget: 0,
                ..doc.clone()
            }
            .over_budget()
        );
        assert!(!doc.overridden());
    }
}
