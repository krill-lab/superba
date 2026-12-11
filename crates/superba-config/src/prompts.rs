//! The global `AGENTS.md` of a Codex home ([`superba_core::prompts`]): read
//! it the way Codex does, and write or delete it safely.
//!
//! - [`read_agents_md`]: the file's text (line breaks as `\n`, no byte order
//!   mark), its hash, whether it is a symbolic link (read through, as Codex
//!   does, but never written), `AGENTS.override.md` and whether Codex reads it
//!   instead (it has text other than white space), and the budget
//!   (`project_doc_max_bytes` of `config.toml`, else Codex's default).
//! - [`write_agents_md`]: refuses a link, something that is not a regular
//!   file, a blank or oversized text ([`superba_core::prompts::check_text`])
//!   and a file that changed since it was read (its sha256); seals the file it
//!   replaces or deletes into the editor's backups
//!   ([`crate::codex_files::EditorStore::agents_backup`]); then writes a staged
//!   copy and renames it over the file after a second check (UTF-8, no byte
//!   order mark, the file's CRLF line breaks kept, its mode kept or 0644), or
//!   removes the file after the same check.
//!
//! Developer instructions need nothing here: they are an ordinary Codex
//! setting written by the settings engine (`developer_instructions`).

use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use superba_core::prompts::{
    DEFAULT_PROJECT_DOC_MAX_BYTES, PROJECT_DOC_MAX_BYTES, PROMPT_MAX_BYTES, check_text, texts,
};
use superba_core::{
    AgentsMdBackup, AgentsOverride, BackupSource, CodexHome, Error, LocalizedText, Result,
    Timestamp,
};

use crate::codex_files::{EditorStore, uses_crlf};
use crate::fsx::{self, Mode};

/// The most bytes read from an `AGENTS.md` that Superba will not edit anyway
/// (a larger file is only measured).
const READ_LIMIT: u64 = 4 * 1024 * 1024;

/// What [`read_agents_md`] found (the backups and the time are the caller's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentsMdRead {
    /// `<home>/AGENTS.md`.
    pub path: PathBuf,
    /// Its text (`\n` line breaks, no byte order mark); `None` = absent or
    /// not readable as text.
    pub text: Option<String>,
    /// sha256 of the bytes (`None` = absent).
    pub sha256: Option<String>,
    /// Size in bytes.
    pub size: u64,
    /// CRLF line breaks.
    pub crlf: bool,
    /// The file is a symbolic link to this path.
    pub link: Option<PathBuf>,
    /// `AGENTS.override.md`, when it exists.
    pub override_file: Option<AgentsOverride>,
    /// The budget (0 = none).
    pub budget: u64,
    /// The budget comes from `config.toml`.
    pub budget_configured: bool,
    /// Why it cannot be saved.
    pub read_only: Option<LocalizedText>,
}

/// `project_doc_max_bytes` of `config.toml` (a non-negative integer), else
/// Codex's default; the flag says whether `config.toml` set it.
pub fn budget(config_toml: Option<&[u8]>) -> (u64, bool) {
    let configured = crate::settings::read_config_values(config_toml)
        .ok()
        .and_then(|values| match values.get(PROJECT_DOC_MAX_BYTES) {
            Some(superba_core::SettingValue::Integer(n)) if *n >= 0 => Some(*n as u64),
            _ => None,
        });
    match configured {
        Some(n) => (n, true),
        None => (DEFAULT_PROJECT_DOC_MAX_BYTES, false),
    }
}

/// The text of file bytes for an editor: no byte order mark, `\n` line
/// breaks; `None` when not UTF-8.
pub fn editor_text(bytes: &[u8]) -> Option<(String, bool)> {
    let text = superba_core::codex_files::text_of(bytes)?;
    let crlf = uses_crlf(&text);
    Some((
        if crlf {
            text.replace("\r\n", "\n")
        } else {
            text
        },
        crlf,
    ))
}

/// The link target of `path` when it is a symbolic link.
fn link_target(path: &Path) -> Option<PathBuf> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => {
            Some(fs::read_link(path).unwrap_or_else(|_| path.to_path_buf()))
        }
        _ => None,
    }
}

/// Read at most `limit` bytes of `path` (following links, as Codex does).
fn read_capped(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    fs::File::open(path)?.take(limit).read_to_end(&mut out)?;
    Ok(out)
}

/// `AGENTS.override.md` as Codex sees it: a regular file (links followed)
/// that has text other than white space is read instead of `AGENTS.md`.
fn read_override(home: &CodexHome) -> Option<AgentsOverride> {
    let path = home.agents_override_md();
    let meta = fs::metadata(&path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let active = match read_capped(&path, READ_LIMIT) {
        Ok(bytes) => !String::from_utf8_lossy(&bytes).trim().is_empty(),
        // Unreadable: Codex warns and keeps its last good text; say it may
        // be read instead.
        Err(_) => meta.len() > 0,
    };
    Some(AgentsOverride {
        path,
        size: meta.len(),
        active,
    })
}

/// Read the global `AGENTS.md` of `home` (see the module docs).
/// `config_toml` gives the budget.
pub fn read_agents_md(home: &CodexHome, config_toml: Option<&[u8]>) -> AgentsMdRead {
    let path = home.agents_md();
    let (budget, budget_configured) = budget(config_toml);
    let mut out = AgentsMdRead {
        link: link_target(&path),
        override_file: read_override(home),
        path,
        text: None,
        sha256: None,
        size: 0,
        crlf: false,
        budget,
        budget_configured,
        read_only: None,
    };
    let meta = match fs::metadata(&out.path) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            // A dangling link: nothing to read, still not written through.
            if let Some(target) = &out.link {
                out.read_only = Some(texts::link(&target.to_string_lossy()));
            }
            return out;
        }
        Err(e) => {
            out.read_only = Some(texts::unreadable(&e.to_string()));
            return out;
        }
    };
    out.size = meta.len();
    if !meta.is_file() {
        out.read_only = Some(texts::not_file());
        return out;
    }
    if meta.len() > READ_LIMIT {
        out.read_only = Some(texts::too_large(meta.len()));
        return out;
    }
    let bytes = match read_capped(&out.path, READ_LIMIT) {
        Ok(b) => b,
        Err(e) => {
            out.read_only = Some(texts::unreadable(&e.to_string()));
            return out;
        }
    };
    out.size = bytes.len() as u64;
    out.sha256 = Some(fsx::sha256_hex(&bytes));
    match editor_text(&bytes) {
        Some((text, crlf)) => {
            out.text = Some(text);
            out.crlf = crlf;
        }
        None => out.read_only = Some(texts::not_utf8()),
    }
    if out.read_only.is_none() {
        if let Some(target) = &out.link {
            out.read_only = Some(texts::link(&target.to_string_lossy()));
        } else if bytes.len() > PROMPT_MAX_BYTES {
            out.read_only = Some(texts::too_large(bytes.len() as u64));
        }
    }
    out
}

/// A write of the global `AGENTS.md`.
#[derive(Clone, Debug)]
pub struct AgentsMdWrite<'a> {
    /// The new text (`\n` or the file's line breaks; `None` = delete).
    pub text: Option<&'a str>,
    /// sha256 of the file when it was read (`None` = it did not exist).
    pub expected: Option<&'a str>,
    /// Why the backup is taken.
    pub source: BackupSource,
    /// Now.
    pub at: Timestamp,
}

/// What [`write_agents_md`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentsMdWritten {
    /// The file.
    pub path: PathBuf,
    /// sha256 of the new file (`None` = deleted or absent).
    pub sha256: Option<String>,
    /// The backup of the replaced or deleted file.
    pub backup: Option<AgentsMdBackup>,
    /// Nothing changed (the file already held the text, or there was nothing
    /// to delete).
    pub unchanged: bool,
}

/// The file at `path` must still hold `expected` and be a regular file that
/// is not a link; returns its bytes (`None` = absent).
fn check_current(path: &Path, expected: Option<&str>) -> Result<Option<Vec<u8>>> {
    if let Some(target) = link_target(path) {
        return Err(Error::Conflict {
            message: texts::link(&target.to_string_lossy()).render_fallback(),
        });
    }
    match fs::symlink_metadata(path) {
        Ok(m) if !m.is_file() => {
            return Err(Error::Conflict {
                message: texts::not_file().render_fallback(),
            });
        }
        Ok(m) if m.len() > READ_LIMIT => {
            return Err(Error::Conflict {
                message: texts::too_large(m.len()).render_fallback(),
            });
        }
        _ => {}
    }
    let current = fsx::read_optional(path)?;
    if current.as_deref().map(fsx::sha256_hex).as_deref() != expected {
        return Err(Error::Conflict {
            message: format!(
                "{} changed since it was read; read it again (nothing was written)",
                path.display()
            ),
        });
    }
    Ok(current)
}

/// The bytes to write for `text` over `current`: UTF-8 without a byte order
/// mark, with the current file's CRLF line breaks when it used them.
pub fn new_bytes(text: &str, current: Option<&[u8]>) -> Vec<u8> {
    let crlf = current.and_then(editor_text).is_some_and(|(_, crlf)| crlf);
    let lf = text.replace("\r\n", "\n");
    if crlf {
        lf.replace('\n', "\r\n").into_bytes()
    } else {
        lf.into_bytes()
    }
}

/// Write or delete the global `AGENTS.md` of `home` (see the module docs).
pub fn write_agents_md(
    home: &CodexHome,
    store: &EditorStore,
    write: AgentsMdWrite<'_>,
) -> Result<AgentsMdWritten> {
    let path = home.agents_md();
    if let Some(text) = write.text {
        check_text(text).map_err(|p| Error::invalid(p.text().render_fallback()))?;
    }
    let current = check_current(&path, write.expected)?;
    let new = write.text.map(|t| new_bytes(t, current.as_deref()));
    if current == new {
        return Ok(AgentsMdWritten {
            sha256: new.as_deref().map(fsx::sha256_hex),
            path,
            backup: None,
            unchanged: true,
        });
    }
    let backup = match &current {
        Some(old) => Some(store.agents_backup(&path, old, write.source, write.at)?),
        None => None,
    };
    match &new {
        Some(bytes) => {
            let temp = fsx::stage(&path, bytes, Mode::PreserveOrPublic)?;
            // Checked again right before the rename: a change, or a link put
            // in its place, since the first check is not overwritten.
            if let Err(e) = check_current(&path, write.expected) {
                let _ = fs::remove_file(&temp);
                return Err(e);
            }
            if let Err(e) = fsx::publish(&temp, &path) {
                let _ = fs::remove_file(&temp);
                return Err(e);
            }
        }
        None => {
            check_current(&path, write.expected)?;
            fsx::remove_if_exists(&path)?;
        }
    }
    Ok(AgentsMdWritten {
        sha256: new.as_deref().map(fsx::sha256_hex),
        path,
        backup,
        unchanged: false,
    })
}
