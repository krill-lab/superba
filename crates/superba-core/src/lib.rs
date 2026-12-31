//! # superba-core
//!
//! Shared domain types, the built-in site catalog and the trait contracts of
//! Superba, a cross-platform launcher that configures OpenAI Codex (desktop app,
//! CLI and SSH remote hosts) for Krill or other sites, with hot switching and
//! restore.
//!
//! This crate has no IO-heavy dependencies. Every other crate depends on it and
//! implements one of the traits in [`traits`]; see `ARCHITECTURE.md` at the
//! repository root for the crate map and the data flow of a switch.
//!
//! Module guide:
//! - [`site`], [`catalog`], [`origin`]: sites, lines, the Krill catalog, URL rules.
//! - [`auth`], [`profile`], [`secret`], [`target`]: what to switch to and where.
//! - [`settings`]: Codex settings of a profile, auth choice, the catalog view and
//!   the settings engine's plans, diffs and `codex features list` cross-check.
//! - [`paths`]: `CODEX_HOME` / data-dir resolution with injectable env and home.
//! - [`codex`]: verified Codex / desktop-app facts (keys, env vars, IPC, versions).
//! - [`config`], [`env`], [`caps`], [`sessions`], [`app`], [`remote`]: request and
//!   response types of each component trait.
//! - [`plan`]: restart decisions, switch plans, execution events and the overview.
//! - [`traits`]: the component contracts.
//! - [`usage`]: account balance and usage data from standard endpoints.
//! - [`ownership`]: coexistence with those tools: external changes to what
//!   Superba owns, who made them, take-over and hand-off.
//! - [`import`]: provider and usage import from other tools (cc-switch, AI Toolbox).
//! - [`compaction`]: a provider's remote compaction support (check, choice, effect).
//! - [`runtime`]: what the running Codex consumers actually use, and stopping
//!   them for the user.
//! - [`claude`]: Claude Code as a second harness (its `settings.json`, the
//!   Anthropic endpoint, model slots and capabilities; user bug 79).
//! - [`codex_files`]: editing `config.toml` and `auth.json` by hand (open,
//!   check, save with a backup, restore; GitHub issue 9).
//! - [`prompts`]: what Codex adds to its prompt that Superba edits (the
//!   developer instructions and the global `AGENTS.md`).
//! - [`router`]: router mode settings and status; [`views`]: settings page rows,
//!   settings edits and the settings part of a plan.
//! - v0.3: [`models`] (model lists, overrides, speed tiers, the catalog file),
//!   [`requests`] (the router's request log and prices), [`versions`] (Codex and
//!   app versions, the Codex store, pinning, [`VersionStore`]), [`feeds`] (signed
//!   data feeds, [`FeedSource`]); remote host sync types live in [`remote`].
//! - [`persistent`]: persistent mode's time budget (the catalog field and the
//!   profile's limit on it).
//! - [`tools`]: coding-agent tools Superba installs, updates and removes
//!   (Claude Code, dsh, opencode, pi, ZCode, WorkBuddy, Gemini CLI).
//! - [`i18n`], [`time`], [`error`]: infrastructure.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod app;
pub mod auth;
pub mod autostart;
pub mod caps;
pub mod catalog;
pub mod chatgpt;
pub mod claude;
pub mod codex;
pub mod codex_files;
pub mod compaction;
pub mod config;
pub mod data;
pub mod deeplink;
pub mod env;
pub mod error;
pub mod fdlimit;
pub mod feeds;
pub mod harness;
pub mod i18n;
pub mod ids;
pub mod import;
pub mod lost_projects;
pub mod models;
pub mod notify;
pub mod origin;
pub mod ownership;
pub mod paths;
pub mod persistent;
pub mod plan;
pub mod process;
pub mod profile;
pub mod prompts;
pub mod remote;
pub mod requests;
pub mod router;
pub mod router_catalog;
pub mod runtime;
pub mod secret;
pub mod selfupdate;
pub mod session_progress;
pub mod sessions;
pub mod settings;
pub mod site;
pub mod target;
pub mod time;
pub mod tools;
pub mod traits;
pub mod transports;
pub mod update_control;
pub mod usage;
pub mod versions;
pub mod views;
pub mod wsl;

pub use app::*;
pub use auth::*;
pub use caps::*;
pub use chatgpt::{
    ChatGptAccount, ChatGptLoginEvents, ChatGptLoginPrompt, ChatGptQuota, ChatGptWindow,
};
pub use claude::{
    AnthropicAuth, AnthropicEndpoint, ClaudeApplied, ClaudeApplyReport, ClaudeCapability,
    ClaudeChange, ClaudeConfig, ClaudeDiagnostics, ClaudeEnvConflict, ClaudeFileStatus, ClaudeHome,
    ClaudeInstall, ClaudeModelRow, ClaudeModels, ClaudeModelsRequest, ClaudeModelsView, ClaudePlan,
    ClaudePlanKind, ClaudeProbe, ClaudeRoute, ClaudeSlot, ClaudeView, PickerRow, SlotModel,
};
pub use codex::CodexVersion;
pub use codex_files::{
    BackupSource, CodexFileBackup, CodexFileBackupContents, CodexFileBackupQuery, CodexFileDoc,
    CodexFileSave, CodexFileSaved, FileProblem, FileSchema, ManualEdit, OwnedKey, ProblemKind,
    ProblemSeverity, SaveReason,
};
pub use compaction::*;
pub use config::*;
pub use deeplink::{ImportLink, LinkError};
pub use env::{
    EnvApplied, EnvEdit, EnvEditAction, EnvLocation, EnvObservation, EnvOp, EnvPlan, EnvReport,
    EnvSnapshot, PersistedValue, RcLine, ShellKind,
};
pub use error::{Error, Result};
pub use feeds::*;
pub use i18n::{Catalog, Locale, LocalizedText, Notice, Severity};
pub use ids::*;
pub use import::*;
pub use lost_projects::*;
pub use models::*;
pub use notify::{
    ChannelField, ChannelKind, ChannelOutcome, ChannelResult, EventKind, HookRequest, HookState,
    HookView, NotifyChannel, NotifyContent, NotifyEvent, NotifyHooks, NotifyReport, NotifySecrets,
    NotifySettings, NotifySkip, NotifyTriggers, QuietHours, RateLimit, SendOptions, TurnTokens,
};
pub use origin::{CodexPath, Origin};
pub use ownership::*;
pub use paths::{CodexHome, DataDir, EnvSource, LocalContext, MapEnv, ProcessEnv};
pub use persistent::*;
pub use plan::*;
pub use profile::*;
pub use prompts::{
    AgentsMdBackup, AgentsMdBackupContents, AgentsMdDoc, AgentsMdSave, AgentsMdSaved,
    AgentsOverride, DeveloperPrompt, PromptProblem, PromptsView,
};
pub use remote::*;
pub use requests::*;
pub use router::*;
pub use router_catalog::*;
pub use runtime::*;
pub use secret::*;
pub use selfupdate::*;
pub use session_progress::*;
pub use sessions::*;
pub use settings::*;
pub use site::*;
pub use target::*;
pub use time::{Clock, Countdown, LocalTime, ManualClock, SystemClock, Timestamp};
pub use tools::*;
pub use traits::*;
pub use transports::*;
pub use update_control::UpdateControl;
pub use usage::*;
pub use versions::*;
pub use views::*;
pub use wsl::{RouterPath, WslDistro, WslNetworking};

/// Re-exported so implementors use the same macro version as the trait definitions.
pub use async_trait::async_trait;
