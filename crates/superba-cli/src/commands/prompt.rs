//! `spb prompt`: what Codex adds to its prompt that Superba edits.
//!
//! - `developer`: `developer_instructions`, an ordinary Codex setting stored
//!   in a profile (`spb settings set developer_instructions …` with the text
//!   read from a file or stdin): the applied key-based profile, or
//!   `--profile`; written into `config.toml` when that profile is applied.
//!   `clear` stores it as removed (the key is deleted at the next switch).
//! - `agents`: this computer's global `AGENTS.md` in the Codex home, written
//!   at once after an encrypted backup; `clear` deletes the file (after a
//!   backup); `backups` and `restore <id>` put an earlier text back.

use std::path::Path;

use superba_core::prompts::{DEVELOPER_INSTRUCTIONS, check_text, texts};
use superba_core::{
    AgentsMdDoc, AgentsMdSave, AgentsMdSaved, DeveloperPrompt, Error, ProfileId, PromptsView,
    SaveReason, SettingEntry, SettingValue, SettingsEdit,
};

use super::{Result, settings, usage};
use crate::{Output, PromptArg, PromptCommand, Runtime, exit, text::text};

pub(super) async fn run(command: &PromptCommand, rt: &Runtime, out: &mut Output) -> Result {
    match command {
        PromptCommand::Show { which, profile } => {
            let view = view(rt, profile.as_deref()).await?;
            match which {
                Some(PromptArg::Developer) => {
                    show_developer(&view.developer, out)?;
                    out.value(&view.developer)?;
                }
                Some(PromptArg::Agents) => {
                    show_agents(&view.agents, out)?;
                    out.value(&view.agents)?;
                }
                None => {
                    show_developer(&view.developer, out)?;
                    out.data_line("")?;
                    show_agents(&view.agents, out)?;
                    out.value(&view)?;
                }
            }
            Ok(exit::OK)
        }
        PromptCommand::Set {
            which,
            file,
            profile,
        } => {
            let new = read_text(file.as_deref(), rt, out)?;
            match which {
                PromptArg::Developer => {
                    settings::edit(
                        SettingsEdit {
                            profile_id: profile.as_deref().map(ProfileId::new),
                            set: vec![(DEVELOPER_INSTRUCTIONS.into(), SettingValue::String(new))],
                            ..SettingsEdit::default()
                        },
                        rt,
                        out,
                    )
                    .await
                }
                PromptArg::Agents => {
                    local_only(profile.as_deref(), out)?;
                    let doc = editable(rt, out).await?;
                    let saved = save(rt, &doc, Some(new), SaveReason::Edit).await?;
                    report(&saved, out)
                }
            }
        }
        PromptCommand::Clear { which, profile } => match which {
            PromptArg::Developer => {
                settings::edit(
                    SettingsEdit {
                        profile_id: profile.as_deref().map(ProfileId::new),
                        reset: vec![DEVELOPER_INSTRUCTIONS.into()],
                        ..SettingsEdit::default()
                    },
                    rt,
                    out,
                )
                .await
            }
            PromptArg::Agents => {
                local_only(profile.as_deref(), out)?;
                let doc = editable(rt, out).await?;
                if !doc.exists() {
                    out.line(text("cli.prompt.nothing_to_clear").arg("path", path(&doc.path)))?;
                    out.value(&doc)?;
                    return Ok(exit::OK);
                }
                let saved = save(rt, &doc, None, SaveReason::Edit).await?;
                report(&saved, out)
            }
        },
        PromptCommand::Backups => {
            let doc = view(rt, None).await?.agents;
            let rows = doc
                .backups
                .iter()
                .map(|b| {
                    vec![
                        b.id.clone(),
                        out.time(b.at),
                        out.render(&b.source.text()),
                        b.size.to_string(),
                    ]
                })
                .collect::<Vec<_>>();
            out.section_table(
                "cli.prompt.backups_title",
                &[
                    "cli.config.col_id",
                    "cli.config.col_time",
                    "cli.config.col_source",
                    "cli.config.col_size",
                ],
                rows,
            )?;
            if !doc.backups.is_empty() {
                out.line(text("cli.prompt.restore_hint").arg("binary", out.binary))?;
            }
            out.value(&doc.backups)?;
            Ok(exit::OK)
        }
        PromptCommand::Restore { id } => {
            let backup = rt.service.agents_md_backup(id).await?;
            let Some(new) = backup.text else {
                return Err(usage(out, texts::not_utf8()));
            };
            let doc = editable(rt, out).await?;
            out.line(
                text("cli.config.restoring")
                    .arg("id", id)
                    .arg_text("source", backup.backup.source.text())
                    .arg("time", out.time(backup.backup.at))
                    .arg("path", path(&doc.path)),
            )?;
            if doc.text.as_deref() == Some(new.as_str()) {
                out.line(text("cli.config.same_as_backup"))?;
                out.value(&doc)?;
                return Ok(exit::OK);
            }
            let saved = save(
                rt,
                &doc,
                Some(new),
                SaveReason::Restore { backup: id.clone() },
            )
            .await?;
            report(&saved, out)
        }
    }
}

async fn view(rt: &Runtime, profile: Option<&str>) -> Result<PromptsView> {
    Ok(rt.service.prompts(profile.map(ProfileId::new)).await?)
}

fn path(p: &Path) -> String {
    superba_core::paths::display_path(p)
}

/// `AGENTS.md` is this computer's, not a profile's.
fn local_only(profile: Option<&str>, out: &Output) -> Result<()> {
    match profile {
        Some(_) => Err(usage(out, text("cli.prompt.agents_no_profile"))),
        None => Ok(()),
    }
}

/// The global `AGENTS.md` as read now; refused when Superba does not write it.
async fn editable(rt: &Runtime, out: &Output) -> Result<AgentsMdDoc> {
    let doc = view(rt, None).await?.agents;
    if let Some(why) = &doc.read_only {
        return Err(Error::Conflict {
            message: out.render(why),
        }
        .into());
    }
    Ok(doc)
}

/// The new text: `--file` or all of stdin; blank or oversized text is refused
/// (clear removes a prompt instead of saving it empty).
fn read_text(file: Option<&Path>, rt: &Runtime, out: &mut Output) -> Result<String> {
    let raw = match file {
        Some(file) => std::fs::read(file).map_err(|e| Error::io(file, &e))?,
        None => {
            if rt.interactive {
                out.stderr_line(&text("cli.prompt.typing"))?;
            }
            (rt.read_stdin_all)()
                .map_err(|_| Error::other(out.label("cli.error.stdin")))?
                .into_bytes()
        }
    };
    let Some(new) = superba_core::codex_files::text_of(&raw) else {
        return Err(usage(out, text("cli.prompt.not_utf8")));
    };
    if let Err(problem) = check_text(&new) {
        return Err(usage(out, problem.text()));
    }
    Ok(new)
}

async fn save(
    rt: &Runtime,
    doc: &AgentsMdDoc,
    new: Option<String>,
    reason: SaveReason,
) -> Result<AgentsMdSaved> {
    Ok(rt
        .service
        .save_agents_md(AgentsMdSave {
            text: new,
            base_sha256: doc.sha256.clone(),
            reason,
        })
        .await?)
}

fn report(saved: &AgentsMdSaved, out: &mut Output) -> Result {
    let shown = path(&saved.path);
    if saved.unchanged {
        out.line(text("cli.config.unchanged"))?;
    } else if saved.sha256.is_some() {
        out.line(text("cli.config.saved").arg("path", &shown))?;
    } else {
        out.line(text("cli.prompt.deleted").arg("path", &shown))?;
    }
    match &saved.backup {
        Some(b) => out.line(
            text("cli.prompt.backup")
                .arg("id", &b.id)
                .arg("binary", out.binary),
        )?,
        None if !saved.unchanged => out.line(text("cli.config.no_backup"))?,
        None => {}
    }
    for note in &saved.notes {
        out.notice(note)?;
    }
    out.value(saved)?;
    Ok(exit::OK)
}

fn bytes(out: &Output, n: u64) -> String {
    out.render(&text("cli.prompt.bytes").arg("n", n))
}

fn show_developer(d: &DeveloperPrompt, out: &mut Output) -> Result<()> {
    out.line(text("cli.prompt.developer_title"))?;
    if let Some(why) = &d.read_only {
        out.line(why.clone())?;
    }
    if let (Some(id), Some(name)) = (&d.profile_id, &d.profile_name) {
        let state = if d.applied {
            "cli.prompt.applied"
        } else {
            "cli.prompt.not_applied"
        };
        out.field(
            "cli.label.profile_used",
            out.render(
                &text("cli.prompt.profile")
                    .arg("name", name)
                    .arg("id", id)
                    .arg("state", out.label(state)),
            ),
        )?;
        let stored = match &d.managed {
            None => out.label("cli.prompt.not_managed"),
            Some(SettingEntry::Unset) => out.label("cli.settings.removed"),
            Some(SettingEntry::Set(SettingValue::String(s))) => bytes(out, s.len() as u64),
            Some(other) => other.to_toml_repr().unwrap_or_else(|| out.none()),
        };
        out.field("cli.prompt.stored", stored)?;
    }
    let current = match (&d.current, d.current_not_text) {
        (Some(s), _) => bytes(out, s.len() as u64),
        (None, true) => out.label("cli.prompt.not_text"),
        (None, false) => out.label("cli.config.unset"),
    };
    out.field(
        "cli.prompt.in_config",
        out.render(
            &text("cli.prompt.in_file")
                .arg("value", current)
                .arg("path", path(&d.config_path)),
        ),
    )?;
    if d.waiting()
        && let Some(id) = &d.profile_id
    {
        out.line(
            text("cli.prompt.waiting")
                .arg("profile", id)
                .arg("binary", out.binary),
        )?;
    }
    out.line(texts::developer_effect())?;
    text_block(d.text(), out)
}

fn show_agents(a: &AgentsMdDoc, out: &mut Output) -> Result<()> {
    out.line(text("cli.prompt.agents_title"))?;
    out.field("cli.prompt.file", path(&a.path))?;
    if let Some(why) = &a.read_only {
        out.line(why.clone())?;
    }
    if a.exists() {
        let size = if a.budget > 0 {
            text("cli.prompt.size_of_budget")
                .arg("size", a.counted_bytes())
                .arg("budget", a.budget)
        } else {
            text("cli.prompt.size_no_budget").arg("size", a.counted_bytes())
        };
        out.field("cli.prompt.size", out.render(&size))?;
        if a.over_budget() {
            out.line(texts::over_budget(a.counted_bytes(), a.budget))?;
        }
    } else if a.read_only.is_none() {
        out.line(text("cli.prompt.no_file"))?;
    }
    match &a.override_file {
        Some(o) if o.active => out.line(texts::overridden(&path(&o.path)))?,
        Some(o) => out.line(text("cli.prompt.override_blank").arg("path", path(&o.path)))?,
        None => {}
    }
    out.line(texts::agents_effect())?;
    if !a.backups.is_empty() {
        out.line(
            text("cli.prompt.backups_count")
                .arg("n", a.backups.len())
                .arg("binary", out.binary),
        )?;
    }
    text_block(a.text.as_deref(), out)
}

/// The text between two rules, as it is.
fn text_block(body: Option<&str>, out: &mut Output) -> Result<()> {
    let Some(body) = body else {
        return Ok(());
    };
    out.data_line("-----")?;
    for line in body.lines() {
        out.data_line(line)?;
    }
    out.data_line("-----")?;
    Ok(())
}
