//! Persistent mode's time budget ("持续模式", reasoning effort `persistent`,
//! "Keep working on long-running tasks").
//!
//! Facts (Codex rust-v0.177.0-alpha.4 to 0.177.4, verified in the source):
//! - The budget is no `config.toml` key: it is the model catalog entry's
//!   `model_messages.persistent_turn_budget` = `{instructions,
//!   deadline_template, budget_seconds, refresh_interval_seconds?}`
//!   (`codex-rs/protocol/src/openai_models.rs` `PersistentTurnBudget`). Codex
//!   0.177.0-alpha.4 is the first build that parses it; older builds ignore the
//!   unknown field.
//! - Codex uses it only when the turn's effective effort is `persistent` and
//!   the root turn is not capability-restricted
//!   (`core/src/session/step_context.rs`). It puts the instructions and
//!   `deadline_template` (with `{{ deadline }}` = turn start + `budget_seconds`,
//!   UTC) into a developer section; it never stops the turn. With a
//!   non-zero `refresh_interval_seconds` the first model request at least
//!   that long after the start (or the last renewal) restarts the budget;
//!   without one the deadline is fixed (`core/src/session/time_reminder.rs`).
//! - Upstream only `gpt-6.3-astra` has one (24 hours, renewed after 12;
//!   bundled from rust-v0.177.2 on). Superba's model list carries it so that
//!   older consumers get it through the catalog file Superba writes.
//!
//! [`PersistentLimit`] is the profile's setting on top of it (the settings
//! page's "持续模式时间上限"), applied to every catalog entry Superba writes
//! that has a budget.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::codex::CodexVersion;
use crate::error::{Error, Result};

/// First Codex version that reads `model_messages.persistent_turn_budget`:
/// 0.177.0-alpha.4. Compared with the pre-release (not with
/// [`CodexVersion::meets`]): the desktop app 26.1209.21633 bundles
/// 0.177.0-alpha.2.1, which does not read it.
pub fn persistent_turn_budget_since() -> CodexVersion {
    CodexVersion {
        pre: Some("alpha.4".into()),
        ..CodexVersion::new(0, 177, 0)
    }
}

/// Shortest time limit the setting accepts, in hours.
pub const MIN_PERSISTENT_HOURS: u32 = 1;
/// Longest time limit the setting accepts, in hours (30 days).
pub const MAX_PERSISTENT_HOURS: u32 = 720;

/// True if `consumer` reads `model_messages.persistent_turn_budget`.
pub fn reads_persistent_turn_budget(consumer: &CodexVersion) -> bool {
    *consumer >= persistent_turn_budget_since()
}

/// A model's persistent-mode time budget, as upstream ships it in
/// `model_messages.persistent_turn_budget` (verbatim), plus where Superba's
/// copy came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistentTurnBudget {
    /// Developer instructions for the turn.
    pub instructions: String,
    /// Text after the instructions; `{{ deadline }}` becomes a UTC time.
    pub deadline_template: String,
    /// Length of the budget.
    pub budget_seconds: u32,
    /// Renew the deadline after this many seconds; `None` or 0 = fixed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_interval_seconds: Option<u32>,
    /// Provenance of Superba's copy (`openai/codex <tag>: <file>`); never
    /// written into a Codex catalog entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl PersistentTurnBudget {
    /// Read `model_messages.persistent_turn_budget` of a Codex catalog entry
    /// (`None` when absent, null or not of the upstream shape).
    pub fn from_codex_entry(entry: &Value) -> Option<Self> {
        Self::from_codex_value(entry.get("model_messages")?.get("persistent_turn_budget")?)
    }

    /// Read a `persistent_turn_budget` object (`None` when it is not one of
    /// the upstream shape).
    pub fn from_codex_value(value: &Value) -> Option<Self> {
        let o = value.as_object()?;
        let text = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned);
        let seconds = |k: &str| {
            o.get(k)
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
        };
        Some(Self {
            instructions: text("instructions")?,
            deadline_template: text("deadline_template")?,
            budget_seconds: seconds("budget_seconds")?,
            refresh_interval_seconds: seconds("refresh_interval_seconds"),
            source: None,
        })
    }

    /// The object Codex reads (the four upstream fields, no provenance).
    pub fn to_codex_value(&self) -> Value {
        let mut o = Map::new();
        o.insert("instructions".into(), json!(self.instructions));
        o.insert("deadline_template".into(), json!(self.deadline_template));
        o.insert("budget_seconds".into(), json!(self.budget_seconds));
        if let Some(r) = self.refresh_interval_seconds {
            o.insert("refresh_interval_seconds".into(), json!(r));
        }
        Value::Object(o)
    }
}

/// The profile's limit on persistent mode's time budget (the settings page's
/// "持续模式时间上限"; Superba's own setting, not a `config.toml` key). Applied
/// to every entry with a budget in the catalog files Superba writes for the
/// profile, when the consumer reads the field
/// ([`reads_persistent_turn_budget`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistentLimit {
    /// Budget in hours ([`MIN_PERSISTENT_HOURS`] to [`MAX_PERSISTENT_HOURS`]);
    /// `None` = the model's own budget.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hours: Option<u32>,
    /// Renew the deadline when half the budget has passed (upstream's ratio,
    /// 12 of 24 hours); `false` keeps it fixed, a real upper limit. `None` =
    /// on (upstream's behaviour).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renew: Option<bool>,
}

impl PersistentLimit {
    /// True when nothing is set (every budget stays as the model has it).
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    /// True when the profile changes budgets: hours set or renewal off.
    pub fn changes_budgets(&self) -> bool {
        self.hours.is_some() || !self.renews()
    }

    /// Whether deadlines are renewed (on unless switched off).
    pub fn renews(&self) -> bool {
        self.renew.unwrap_or(true)
    }

    /// Refuse hours outside [`MIN_PERSISTENT_HOURS`] to [`MAX_PERSISTENT_HOURS`].
    pub fn check(&self) -> Result<()> {
        match self.hours {
            Some(h) if !(MIN_PERSISTENT_HOURS..=MAX_PERSISTENT_HOURS).contains(&h) => {
                Err(Error::invalid(format!(
                    "the persistent mode time limit must be {MIN_PERSISTENT_HOURS} to \
                     {MAX_PERSISTENT_HOURS} hours, not {h}"
                )))
            }
            _ => Ok(()),
        }
    }

    /// Apply the limit to a `persistent_turn_budget` object of a catalog
    /// entry: hours set → `budget_seconds` = hours × 3600 and every
    /// `<n>-hour` in the instructions says the new number; renewal on with
    /// hours set → `refresh_interval_seconds` = half the budget (on without
    /// hours keeps the model's own interval); renewal off → no
    /// `refresh_interval_seconds` (a fixed deadline). Returns true when the
    /// object changed.
    pub fn apply(&self, budget: &mut Map<String, Value>) -> bool {
        let before = budget.clone();
        if let Some(hours) = self.hours {
            let seconds = hours.saturating_mul(3600);
            budget.insert("budget_seconds".into(), json!(seconds));
            if let Some(text) = budget.get("instructions").and_then(Value::as_str) {
                let rewritten = rewrite_hours(text, hours);
                budget.insert("instructions".into(), json!(rewritten));
            }
            if self.renews() {
                budget.insert("refresh_interval_seconds".into(), json!(seconds / 2));
            }
        }
        if !self.renews() {
            budget.shift_remove("refresh_interval_seconds");
        }
        *budget != before
    }
}

/// `text` with the number of every `<digits>-hour` replaced by `hours`
/// (`Use your 24-hour time budget` → `Use your 4-hour time budget`); text
/// without the pattern is returned unchanged.
pub fn rewrite_hours(text: &str, hours: u32) -> String {
    let mut out = String::with_capacity(text.len());
    let mut digits = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c.is_ascii_digit() {
            digits.push(c);
            rest = &rest[1..];
            continue;
        }
        if !digits.is_empty() {
            if rest.starts_with("-hour") {
                out.push_str(&hours.to_string());
            } else {
                out.push_str(&digits);
            }
            digits.clear();
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out.push_str(&digits);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upstream() -> Map<String, Value> {
        json!({
            "instructions": "# Instructions\n\nBe extremely persistent. Use your 24-hour time budget fully.",
            "deadline_template": "The task deadline is {{ deadline }}.",
            "budget_seconds": 86400,
            "refresh_interval_seconds": 43200
        })
        .as_object()
        .cloned()
        .unwrap()
    }

    #[test]
    fn hours_rewrite_the_budget_the_interval_and_the_text() {
        let mut b = upstream();
        let limit = PersistentLimit {
            hours: Some(4),
            renew: None,
        };
        assert!(limit.apply(&mut b));
        assert_eq!(b["budget_seconds"], 14_400);
        assert_eq!(b["refresh_interval_seconds"], 7_200);
        assert_eq!(
            b["instructions"],
            "# Instructions\n\nBe extremely persistent. Use your 4-hour time budget fully."
        );
        assert_eq!(
            b["deadline_template"],
            "The task deadline is {{ deadline }}."
        );
    }

    #[test]
    fn renewal_off_fixes_the_deadline_and_default_changes_nothing() {
        let mut b = upstream();
        let off = PersistentLimit {
            hours: None,
            renew: Some(false),
        };
        assert!(off.changes_budgets());
        assert!(off.apply(&mut b));
        assert!(!b.contains_key("refresh_interval_seconds"));
        assert_eq!(b["budget_seconds"], 86_400);
        let mut b = upstream();
        assert!(!PersistentLimit::default().apply(&mut b));
        assert!(
            !PersistentLimit {
                hours: None,
                renew: Some(true)
            }
            .changes_budgets()
        );
        assert_eq!(b, upstream());
    }

    #[test]
    fn hour_rewrite_only_touches_the_pattern() {
        assert_eq!(
            rewrite_hours("a 24-hour b 3-hours 2 hour", 8),
            "a 8-hour b 8-hours 2 hour"
        );
        assert_eq!(
            rewrite_hours("no pattern here, 24 hours", 8),
            "no pattern here, 24 hours"
        );
        assert_eq!(rewrite_hours("ends with 12", 8), "ends with 12");
        assert_eq!(
            rewrite_hours("“keep going” 24-hour", 1),
            "“keep going” 1-hour"
        );
    }

    #[test]
    fn hours_out_of_range_are_refused() {
        for h in [0, 721] {
            assert!(
                PersistentLimit {
                    hours: Some(h),
                    renew: None
                }
                .check()
                .is_err()
            );
        }
        for h in [1, 720] {
            assert!(
                PersistentLimit {
                    hours: Some(h),
                    renew: None
                }
                .check()
                .is_ok()
            );
        }
    }

    #[test]
    fn the_codex_object_drops_the_provenance() {
        let b = PersistentTurnBudget::from_codex_value(&Value::Object(upstream())).unwrap();
        assert_eq!(b.budget_seconds, 86_400);
        assert_eq!(b.refresh_interval_seconds, Some(43_200));
        let with_source = PersistentTurnBudget {
            source: Some("openai/codex rust-v0.177.2: codex-rs/models-manager/models.json".into()),
            ..b
        };
        assert_eq!(with_source.to_codex_value(), Value::Object(upstream()));
        let reads = |v: &str| reads_persistent_turn_budget(&CodexVersion::parse(v).unwrap());
        assert!(reads("0.177.0-alpha.4"));
        assert!(reads("0.177.0-alpha.10"));
        assert!(reads("0.177.0"));
        assert!(reads("0.177.1"));
        assert!(reads("0.178.0-alpha.1"));
        assert!(!reads("0.177.0-alpha.2.1"));
        assert!(!reads("0.177.0-alpha.3"));
        assert!(!reads("0.176.1"));
    }
}
