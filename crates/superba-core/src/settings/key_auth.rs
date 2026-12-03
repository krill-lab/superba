//! Whether a key-based profile's key can be used on a destination.
//!
//! Key-based profiles authenticate with an API key by default; a Krill profile
//! may ask for a personal access token instead ([`AuthMode::Pat`]), which is
//! used only for direct switches on this computer. The router, WSL
//! distributions and remote hosts always take the key as an API key.

use serde::{Deserialize, Serialize};

use crate::auth::AuthMode;
use crate::caps::LineCaps;
use crate::i18n::LocalizedText;
use crate::site::Site;

/// [`AuthDecision`] for `site` with the line's probe result (`None` = not
/// probed yet: the key is checked when switching).
pub fn key_auth(site: &Site, caps: Option<&LineCaps>) -> AuthDecision {
    key_auth_for(site, caps, AuthMode::ApiKey)
}

/// [`key_auth`] for the mode a profile asks for (`wanted`: [`AuthMode::ApiKey`]
/// or [`AuthMode::Pat`]; anything else is treated as an API key).
pub fn key_auth_for(site: &Site, caps: Option<&LineCaps>, wanted: AuthMode) -> AuthDecision {
    let wanted = if wanted == AuthMode::Pat {
        AuthMode::Pat
    } else {
        AuthMode::ApiKey
    };
    if wanted == AuthMode::Pat && site.supports(AuthMode::ApiKey) && !site.supports(AuthMode::Pat) {
        return AuthDecision {
            mode: None,
            reason: AuthReason::NoPat,
        };
    }
    let reason = if !site.supports(AuthMode::ApiKey) {
        AuthReason::NoKeyMode
    } else if caps.is_some_and(|c| !c.allows(AuthMode::ApiKey)) {
        AuthReason::LineUnavailable
    } else {
        AuthReason::Available
    };
    AuthDecision {
        mode: (reason == AuthReason::Available).then_some(wanted),
        reason,
    }
}

/// Result of [`key_auth`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthDecision {
    /// The mode to use; `None` = the key cannot be used here (the switch is
    /// blocked).
    pub mode: Option<AuthMode>,
    /// Why.
    pub reason: AuthReason,
}

impl AuthDecision {
    /// Text such as "API key" or "The line is unavailable.".
    pub fn text(&self) -> LocalizedText {
        match self.mode {
            Some(mode) => mode.text(),
            None => self.reason.text(),
        }
    }
}

/// Why the API key can (or cannot) be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum AuthReason {
    /// The site takes API keys and the line (if probed) accepts one.
    Available,
    /// The line is unreachable, serves no usable Codex path or refuses API keys.
    LineUnavailable,
    /// The site offers no key-based auth mode.
    NoKeyMode,
    /// A personal access token was asked for, but the site has no account
    /// endpoints for one (only Krill lines do).
    NoPat,
}

impl AuthReason {
    /// Display text.
    pub fn text(self) -> LocalizedText {
        match self {
            AuthReason::Available => LocalizedText::new("auth_mode.apikey", "API key"),
            AuthReason::LineUnavailable => {
                LocalizedText::new("auth_reason.line_unavailable", "The line is unavailable.")
            }
            AuthReason::NoKeyMode => {
                LocalizedText::new("auth_reason.no_key_mode", "This site does not use keys.")
            }
            AuthReason::NoPat => LocalizedText::new(
                "auth_reason.no_pat",
                "Only Krill lines take a personal access token; use an API key for this site.",
            ),
        }
    }
}
