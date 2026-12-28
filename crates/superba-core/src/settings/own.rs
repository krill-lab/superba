//! Superba's own settings on the Codex settings page and in `spb settings`:
//! entries with no `config.toml` key. They live under the `superba.` path
//! prefix (Codex has no such key), are stored with the profile (like the
//! profile's Codex settings) and applied by Superba itself. Never written into
//! `config.toml`: [`super::CodexSettings`] refuses the prefix.

use serde::{Deserialize, Serialize};

use crate::codex::CodexVersion;
use crate::error::{Error, Result};
use crate::i18n::LocalizedText;
use crate::persistent::{
    MAX_PERSISTENT_HOURS, MIN_PERSISTENT_HOURS, persistent_turn_budget_since,
    reads_persistent_turn_budget,
};
use crate::profile::Profile;

use super::{CatalogKey, SettingKind, SettingValue};

/// First segment of every own setting's path.
pub const OWN_SETTINGS_PREFIX: &str = "superba";

/// Oldest Codex the settings catalog covers; all of them read an MCP server's
/// `url`.
const VIDEO_TOOLS_SINCE: CodexVersion = CodexVersion::new(0, 131, 0);

const VIDEO_TOOLS_DESCRIPTION: &str = "Gives Codex the Krill relay's tools for watching a video (MP4 or WebM, up to 100 MB): the model uploads the file you name and looks at its pictures. Works only while the local router is on and for Krill providers; written into config.toml as the MCP server `krill_video` at the next switch, without a key. With a personal access token through the router the same tools are there without this setting. The upload runs a shell command that needs network access, so Codex may ask for approval. Off by default.";

/// True if `path` is one of Superba's own settings or under their prefix
/// (`superba`, `superba.<...>`).
pub fn is_own_setting_path(path: &str) -> bool {
    path == OWN_SETTINGS_PREFIX
        || path
            .strip_prefix(OWN_SETTINGS_PREFIX)
            .is_some_and(|rest| rest.starts_with('.'))
}

/// One of Superba's own settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum OwnSetting {
    /// Persistent mode's time limit in hours ([`crate::PersistentLimit::hours`]).
    PersistentHours,
    /// Renew persistent mode's deadline ([`crate::PersistentLimit::renew`]).
    PersistentRenew,
    /// The relay's video tools as an MCP server of the local router
    /// ([`Profile::video_tools`]).
    VideoTools,
}

impl OwnSetting {
    /// Every own setting, in display order.
    pub const ALL: [OwnSetting; 3] = [
        OwnSetting::PersistentHours,
        OwnSetting::PersistentRenew,
        OwnSetting::VideoTools,
    ];

    /// Dotted path (`superba.persistent_turn_budget.hours`).
    pub fn path(self) -> &'static str {
        match self {
            OwnSetting::PersistentHours => "superba.persistent_turn_budget.hours",
            OwnSetting::PersistentRenew => "superba.persistent_turn_budget.renew",
            OwnSetting::VideoTools => "superba.video_tools",
        }
    }

    /// The setting at `path`.
    pub fn from_path(path: &str) -> Option<OwnSetting> {
        Self::ALL.into_iter().find(|s| s.path() == path)
    }

    /// Value shape.
    pub fn kind(self) -> SettingKind {
        match self {
            OwnSetting::PersistentHours => SettingKind::Integer,
            OwnSetting::PersistentRenew | OwnSetting::VideoTools => SettingKind::Boolean,
        }
    }

    /// Inclusive bounds of an integer setting.
    pub fn bounds(self) -> (Option<i64>, Option<i64>) {
        match self {
            OwnSetting::PersistentHours => (
                Some(i64::from(MIN_PERSISTENT_HOURS)),
                Some(i64::from(MAX_PERSISTENT_HOURS)),
            ),
            OwnSetting::PersistentRenew | OwnSetting::VideoTools => (None, None),
        }
    }

    /// The value in effect when unset (`None`: the model decides).
    pub fn default_value(self) -> Option<SettingValue> {
        match self {
            OwnSetting::PersistentHours => None,
            OwnSetting::PersistentRenew => Some(SettingValue::Bool(true)),
            OwnSetting::VideoTools => Some(SettingValue::Bool(false)),
        }
    }

    /// First Codex version the setting has an effect with.
    pub fn since(self) -> CodexVersion {
        match self {
            OwnSetting::PersistentHours | OwnSetting::PersistentRenew => {
                persistent_turn_budget_since()
            }
            OwnSetting::VideoTools => VIDEO_TOOLS_SINCE,
        }
    }

    /// True if a Codex of `version` uses the setting.
    pub fn supported_by(self, version: &CodexVersion) -> bool {
        match self {
            OwnSetting::PersistentHours | OwnSetting::PersistentRenew => {
                reads_persistent_turn_budget(version)
            }
            OwnSetting::VideoTools => *version >= VIDEO_TOOLS_SINCE,
        }
    }

    /// Display name.
    pub fn name(self) -> LocalizedText {
        match self {
            OwnSetting::PersistentHours => LocalizedText::new(
                "own_setting.persistent_hours.name",
                "Persistent mode time limit",
            ),
            OwnSetting::PersistentRenew => {
                LocalizedText::new("own_setting.persistent_renew.name", "Renew at the deadline")
            }
            OwnSetting::VideoTools => {
                LocalizedText::new("own_setting.video_tools.name", "Video understanding tools")
            }
        }
    }

    /// Explanation (Superba's own text, not upstream's).
    pub fn description(self) -> LocalizedText {
        match self {
            OwnSetting::PersistentHours => LocalizedText::new(
                "own_setting.persistent_hours.description",
                "Hours of persistent mode's time budget per turn (reasoning effort `persistent`), 1 to 720; unset = the model's own budget (24 hours for GPT-6.3 Astra). Codex only tells the model the deadline; it does not stop the turn when the deadline passes. Takes effect only for providers whose model catalog Superba writes (API-key providers), with Codex 0.177.0-alpha.4 or later. Currently only GPT-6.3 Astra has a time budget.",
            ),
            OwnSetting::PersistentRenew => LocalizedText::new(
                "own_setting.persistent_renew.description",
                "On (the default, as upstream): once half the time limit has passed, the model's next request moves the deadline to a full time limit from then, so a long task keeps getting more time. Off: the deadline stays at the turn's start plus the time limit, a fixed upper limit. Either way Codex does not stop the turn at the deadline. Applies only to models with a time budget (currently GPT-6.3 Astra).",
            ),
            OwnSetting::VideoTools => LocalizedText::new(
                "own_setting.video_tools.description",
                VIDEO_TOOLS_DESCRIPTION,
            ),
        }
    }

    /// The setting as a catalog key (kind, bounds, default, English text,
    /// first version), for `spb settings` rows.
    pub fn catalog_key(self) -> CatalogKey {
        let mut key = CatalogKey::new(self.path(), self.kind());
        let (min, max) = self.bounds();
        key.minimum = min.map(|m| m as f64);
        key.maximum = max.map(|m| m as f64);
        key.default = self.default_value();
        key.description = Some(self.description().render_fallback());
        key.since = Some(self.since());
        key
    }

    /// The value `profile` stores (`None` = not set).
    pub fn value(self, profile: &Profile) -> Option<SettingValue> {
        let limit = &profile.persistent_limit;
        match self {
            OwnSetting::PersistentHours => limit.hours.map(|h| SettingValue::Integer(h.into())),
            OwnSetting::PersistentRenew => limit.renew.map(SettingValue::Bool),
            OwnSetting::VideoTools => profile.video_tools.then_some(SettingValue::Bool(true)),
        }
    }

    /// Store `value` in `profile` (`None` = unset, back to the default).
    /// Refuses a value of the wrong type or out of bounds.
    pub fn set(self, profile: &mut Profile, value: Option<&SettingValue>) -> Result<()> {
        let path = self.path();
        let limit = &mut profile.persistent_limit;
        match (self, value) {
            (OwnSetting::PersistentHours, None) => limit.hours = None,
            (OwnSetting::PersistentHours, Some(SettingValue::Integer(h))) => {
                let hours = u32::try_from(*h)
                    .ok()
                    .filter(|h| (MIN_PERSISTENT_HOURS..=MAX_PERSISTENT_HOURS).contains(h))
                    .ok_or_else(|| {
                        Error::invalid(format!(
                            "{path}: expected an integer from {MIN_PERSISTENT_HOURS} to \
                             {MAX_PERSISTENT_HOURS}, got {h}"
                        ))
                    })?;
                limit.hours = Some(hours);
            }
            (OwnSetting::PersistentRenew, None) => limit.renew = None,
            (OwnSetting::PersistentRenew, Some(SettingValue::Bool(b))) => limit.renew = Some(*b),
            (OwnSetting::VideoTools, None) => profile.video_tools = false,
            (OwnSetting::VideoTools, Some(SettingValue::Bool(b))) => profile.video_tools = *b,
            (_, Some(other)) => {
                let expected = match self.kind() {
                    SettingKind::Boolean => "true or false".to_owned(),
                    _ => {
                        format!("an integer from {MIN_PERSISTENT_HOURS} to {MAX_PERSISTENT_HOURS}")
                    }
                };
                return Err(Error::invalid(format!(
                    "{path}: expected {expected}, got {other}"
                )));
            }
        }
        Ok(())
    }
}
