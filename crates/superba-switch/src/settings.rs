//! The settings page and `spb settings` through the service: catalog rows of
//! this computer's `config.toml` or of one profile's own settings
//! ([`superba_core::SwitchService::settings_view`]) and edits of the settings a
//! profile manages ([`superba_core::SwitchService::edit_settings`]).
//! Filtering and validation rules are `superba-config`'s settings engine; this
//! module only gathers the inputs (local Codex versions, `config.toml`, catalog).

use std::collections::BTreeMap;

use superba_config::settings::{
    HomeInput, apply_migrations, find_migrations, key_support, read_config_values, validate_value,
};
use superba_core::settings::{OwnSetting, is_own_setting_path};
use superba_core::{
    BuiltinProfile, CatalogKey, CodexSettings, ConfigState, ConsumerKind, ConsumerSupport, Error,
    KeySupport, Locale, Notice, Profile, ProfileId, ProfileSet, Result, SettingEntry, SettingKind,
    SettingRow, SettingsConsumer, SettingsEdit, SettingsEditReport, SettingsScope, SettingsView,
    SettingsViewRequest, TargetId,
};

use crate::Switcher;
use crate::messages::text;
use crate::planner::{local_consumers, owned_setting_paths};

/// `path` equals one of `filters` or lies below one (on a `.` boundary); no
/// filters match everything.
fn matches(path: &str, filters: &[String]) -> bool {
    filters.is_empty()
        || filters.iter().any(|f| {
            let f = f.trim_end_matches('.');
            path == f
                || path
                    .strip_prefix(f)
                    .is_some_and(|rest| rest.starts_with('.'))
        })
}

/// The profile to show or edit: the requested one, else the applied key-based
/// profile, else the last selected one, else the first key-based profile.
pub(crate) fn pick_profile<'a>(
    set: &'a ProfileSet,
    requested: Option<&ProfileId>,
    state: Option<&ConfigState>,
) -> Result<&'a Profile> {
    if let Some(id) = requested {
        let p = set.profile(id).ok_or_else(|| Error::NotFound {
            what: format!("profile {id}"),
        })?;
        if p.is_builtin() {
            return Err(Error::invalid(format!(
                "built-in profile {id} has no Codex settings of its own"
            )));
        }
        return Ok(p);
    }
    let usable = |id: Option<&ProfileId>| {
        id.and_then(|id| set.profile(id))
            .filter(|p| !p.is_builtin())
    };
    usable(
        state
            .and_then(|s| s.active.as_ref())
            .and_then(|a| a.profile_id.as_ref()),
    )
    .or_else(|| usable(set.last_selected.as_ref()))
    .or_else(|| set.profiles.iter().find(|p| !p.is_builtin()))
    .ok_or_else(|| Error::NotFound {
        what: "a profile (add one first)".into(),
    })
}

/// The profile applied on this computer, if any.
fn applied<'a>(set: &'a ProfileSet, state: Option<&ConfigState>) -> Option<&'a Profile> {
    state
        .and_then(|s| s.active.as_ref())
        .and_then(|a| a.profile_id.as_ref())
        .and_then(|id| set.profile(id))
}

/// Why `profile` (built in) has no Codex settings of its own.
fn builtin_note(profile: &Profile) -> Notice {
    let key = match profile.builtin {
        Some(BuiltinProfile::Original) => "switch.settings.builtin_original",
        _ => "switch.settings.builtin_official",
    };
    Notice::info(text(key).arg("profile", &profile.id))
}

/// The profile an edit goes to: the one named (never a built-in one), else
/// the key-based profile applied on this computer.
fn edit_target<'a>(
    set: &'a ProfileSet,
    requested: Option<&ProfileId>,
    state: Option<&ConfigState>,
) -> Result<&'a Profile> {
    if let Some(id) = requested {
        let p = set.profile(id).ok_or_else(|| Error::NotFound {
            what: format!("profile {id}"),
        })?;
        if p.is_builtin() {
            return Err(Error::invalid(format!(
                "{id} is a built-in profile ({}): Superba writes no Codex settings for it, so it \
                 has none of its own; store the setting with a key-based profile (--profile)",
                builtin_words(p.builtin)
            )));
        }
        return Ok(p);
    }
    match applied(set, state) {
        Some(p) if !p.is_builtin() => Ok(p),
        other => Err(Error::invalid(format!(
            "{} is applied on this computer, so Superba writes no Codex settings into config.toml \
             now; store the setting with a key-based profile (--profile <id>), it is written when \
             that profile is applied",
            other.map_or("no provider", |p| builtin_words(p.builtin))
        ))),
    }
}

/// Whether each local consumer uses one of Superba's own settings (by its
/// Codex version).
fn own_support(own: OwnSetting, consumers: &[SettingsConsumer]) -> Vec<ConsumerSupport> {
    consumers
        .iter()
        .map(|c| ConsumerSupport {
            consumer: c.consumer.clone(),
            label: c.label.clone(),
            version: c.version.clone(),
            support: match &c.version {
                Some(v) if own.supported_by(v) => KeySupport::Supported,
                Some(_) => KeySupport::Missing,
                None => KeySupport::Unknown,
            },
            catalog: None,
        })
        .collect()
}

/// An own setting is listed unless the desktop app's Codex (the one Superba
/// writes the model catalog for) is missing or known not to use it.
fn own_listed(own: OwnSetting, consumers: &[SettingsConsumer]) -> bool {
    consumers
        .iter()
        .find(|c| c.consumer == ConsumerKind::DesktopApp)
        .is_some_and(|app| app.version.as_ref().is_none_or(|v| own.supported_by(v)))
}

fn builtin_words(builtin: Option<BuiltinProfile>) -> &'static str {
    match builtin {
        Some(BuiltinProfile::Original) => "the original configuration",
        Some(BuiltinProfile::Official) => "the official login",
        None => "a profile",
    }
}

impl Switcher {
    pub(crate) async fn local_settings_inputs(&self) -> (Vec<SettingsConsumer>, Option<Vec<u8>>) {
        let d = &self.deps;
        let facts = self.monitor.facts().await;
        let installs = facts.installs.clone();
        // The app's pinned Codex reads the home when one is set.
        let installs = match d.profiles.load().await {
            Ok(set) => self.effective_installs(installs, &set).await,
            Err(_) => installs,
        };
        let binaries = facts.binaries.clone();
        let consumers = local_consumers(None, &installs, &binaries);
        let bytes = tokio::fs::read(d.ctx.codex_home().config_toml()).await.ok();
        (consumers, bytes)
    }

    pub(crate) async fn settings_view_impl(
        &self,
        req: SettingsViewRequest,
    ) -> Result<SettingsView> {
        let d = &self.deps;
        let set = d.profiles.load().await?;
        let state = d.config.read_state(&d.ctx.codex_home()).await.ok();
        let mut notes = Vec::new();
        // No profile asked for: this computer's config.toml, with what the
        // applied key-based profile writes into it. A profile asked for: its
        // own settings only.
        let (scope, profile) = match &req.profile_id {
            None => {
                let applied = applied(&set, state.as_ref());
                match applied {
                    Some(p) if !p.is_builtin() => (SettingsScope::Computer, Some(p)),
                    Some(p) => {
                        let key = match p.builtin {
                            Some(BuiltinProfile::Original) => "switch.settings.computer_original",
                            _ => "switch.settings.computer_official",
                        };
                        notes.push(Notice::info(text(key)));
                        (SettingsScope::Computer, None)
                    }
                    None => {
                        notes.push(Notice::info(text("switch.settings.computer_none")));
                        (SettingsScope::Computer, None)
                    }
                }
            }
            Some(id) => {
                let p = set.profile(id).ok_or_else(|| Error::NotFound {
                    what: format!("profile {id}"),
                })?;
                if p.is_builtin() {
                    notes.push(builtin_note(p));
                }
                (SettingsScope::Profile, Some(p))
            }
        };
        let builtin = profile.and_then(|p| p.builtin);
        let managed = profile
            .filter(|p| !p.is_builtin())
            .map(|p| p.codex_settings.clone())
            .unwrap_or_default();
        let own_only = scope == SettingsScope::Profile;
        let (consumers, bytes) = self.local_settings_inputs().await;
        let version = consumers.iter().find_map(|c| c.version.clone());
        let snapshot = d.catalog.snapshot(version.as_ref());
        let current = read_config_values(bytes.as_deref()).unwrap_or_default();
        let mut rows: BTreeMap<String, SettingRow> = BTreeMap::new();
        // Remote hosts the app knows, with the Codex version of their last probe
        // (what a settings sync would skip there).
        let cache = self.cached_hosts();
        let hosts: Vec<(
            SettingsConsumer,
            std::sync::Arc<dyn superba_core::CatalogSource>,
        )> = self
            .app_hosts(None, None)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(superba_core::RemoteHost::is_managed)
            .filter_map(|h| {
                let state = cache.get(&h.target_id)?.state.clone()?;
                Some((
                    SettingsConsumer::new(
                        superba_core::ConsumerKind::Remote {
                            target_id: h.target_id.clone(),
                        },
                        h.label.clone(),
                        state.codex_version.clone(),
                    ),
                    (d.remote_catalog)(&state.os),
                ))
            })
            .collect();
        let host_support = |path: &str| -> Vec<superba_core::ConsumerSupport> {
            hosts
                .iter()
                .flat_map(|(c, cat)| key_support(path, std::slice::from_ref(c), cat.as_ref()))
                .collect()
        };
        let common = d.common_settings.clone();
        let row = |path: &str, key: Option<CatalogKey>, advanced: bool| SettingRow {
            common: common.iter().any(|c| c == path),
            host_support: host_support(path),
            path: path.to_owned(),
            key,
            feature: snapshot
                .as_ref()
                .and_then(|s| s.feature_for_path(path).cloned()),
            zh: (d.explain_zh)(path),
            current: current.get(path).map(|v| v.to_toml_repr()),
            managed: managed.get(path).cloned(),
            support: key_support(path, &consumers, d.catalog.as_ref()),
            advanced,
        };
        match &snapshot {
            Some(snap) => {
                if snap.matched.is_inexact() {
                    notes.push(Notice::info(match &version {
                        Some(installed) => text("switch.settings.catalog_inexact")
                            .arg("version", &snap.codex_version)
                            .arg("installed", installed),
                        None => text("switch.settings.catalog_no_codex")
                            .arg("version", &snap.codex_version),
                    }));
                }
                let shown = |path: &str, advanced: bool| {
                    if own_only {
                        // A profile's own settings, and a path asked for by name
                        // (`spb settings get PATH --profile P`).
                        return matches(path, &req.paths)
                            && (managed.contains(path) || req.paths.iter().any(|p| p == path));
                    }
                    matches(path, &req.paths)
                        && (req.advanced
                            || !advanced
                            || managed.contains(path)
                            || current.contains_key(path))
                };
                for (path, key) in &snap.keys {
                    // Map templates (`model_providers.<name>.*`) are not settings rows.
                    if key.under_map || path.contains('<') {
                        continue;
                    }
                    let feature = snap.feature_for_path(path);
                    let advanced =
                        key.deprecated_hint || feature.is_some_and(|f| !f.stage.in_default_view());
                    if shown(path, advanced) {
                        rows.insert(path.clone(), row(path, Some(key.clone()), advanced));
                    }
                }
                for feature in snap.features.values() {
                    let path = &feature.config_path;
                    if rows.contains_key(path) {
                        continue;
                    }
                    let advanced = !feature.stage.in_default_view();
                    if shown(path, advanced) {
                        let mut key = CatalogKey::new(path.clone(), SettingKind::Boolean);
                        key.default = Some(feature.default_enabled.into());
                        key.description = feature.menu_description.clone();
                        rows.insert(path.clone(), row(path, Some(key), advanced));
                    }
                }
            }
            None => notes.push(Notice::info(text("switch.settings.no_catalog"))),
        }
        // Managed keys the catalog does not know are listed too.
        for (path, _) in managed.iter() {
            if !rows.contains_key(path) && matches(path, &req.paths) {
                rows.insert(path.to_owned(), row(path, None, false));
            }
        }
        // Superba's own settings (no config.toml key): stored with the profile,
        // in effect while it is applied.
        let keyed = profile.filter(|p| !p.is_builtin());
        let applied_here = keyed.is_some_and(|p| {
            state
                .as_ref()
                .and_then(|s| s.active.as_ref())
                .and_then(|a| a.profile_id.as_ref())
                == Some(&p.id)
        });
        let zh = superba_core::Catalog::new(Locale::ZhCn);
        for own in OwnSetting::ALL {
            let path = own.path();
            let stored = keyed.and_then(|p| own.value(p));
            let by_name = req.paths.iter().any(|p| p == path);
            let listed = if own_only {
                stored.is_some() || by_name
            } else {
                stored.is_some() || by_name || own_listed(own, &consumers)
            };
            if !listed || !matches(path, &req.paths) {
                continue;
            }
            rows.insert(
                path.to_owned(),
                SettingRow {
                    path: path.to_owned(),
                    key: Some(own.catalog_key()),
                    feature: None,
                    zh: Some(zh.text(&own.description())),
                    current: stored
                        .as_ref()
                        .filter(|_| applied_here)
                        .map(|v| v.to_toml_repr()),
                    managed: stored.map(SettingEntry::Set),
                    support: own_support(own, &consumers),
                    advanced: false,
                    common: common.iter().any(|c| c == path),
                    host_support: Vec::new(),
                },
            );
        }
        Ok(SettingsView {
            scope,
            profile_id: profile.map(|p| p.id.clone()),
            builtin,
            config_path: Some(d.ctx.codex_home().config_toml()),
            catalog_version: snapshot.as_ref().map(|s| s.codex_version.clone()),
            catalog_match: snapshot.as_ref().map(|s| s.matched.clone()),
            consumers,
            rows: rows.into_values().collect(),
            notes,
        })
    }

    pub(crate) async fn edit_settings_impl(
        &self,
        edit: SettingsEdit,
    ) -> Result<SettingsEditReport> {
        let d = &self.deps;
        let mut set = d.profiles.load().await?;
        let state = d.config.read_state(&d.ctx.codex_home()).await.ok();
        let id = edit_target(&set, edit.profile_id.as_ref(), state.as_ref())?
            .id
            .clone();
        let (consumers, bytes) = self.local_settings_inputs().await;
        let version = consumers.iter().find_map(|c| c.version.clone());
        let snapshot = d.catalog.snapshot(version.as_ref());
        let mut notes = Vec::new();
        let owned = state
            .as_ref()
            .map(|s| owned_setting_paths(s, &set))
            .unwrap_or_default();

        // The profile's own settings are the starting point.
        let profile = set
            .profiles
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| Error::NotFound {
                what: format!("profile {id}"),
            })?;
        let mut settings: CodexSettings = profile.codex_settings.clone();

        // Superba's own settings go into the profile itself (never config.toml).
        let own_of = |path: &str| -> Result<Option<OwnSetting>> {
            match OwnSetting::from_path(path) {
                Some(own) => Ok(Some(own)),
                None if is_own_setting_path(path) => Err(Error::invalid(format!(
                    "{path} is not one of Superba's own settings"
                ))),
                None => Ok(None),
            }
        };
        for (path, value) in &edit.set {
            if let Some(own) = own_of(path)? {
                own.set(profile, Some(value))?;
                for s in own_support(own, &consumers) {
                    if !s.support.may_apply() {
                        notes.push(Notice::info(
                            text("switch.settings.not_supported")
                                .arg("path", path)
                                .arg("consumer", &s.label)
                                .arg_text("support", s.support.text()),
                        ));
                    }
                }
            }
        }
        for path in edit.reset.iter().chain(&edit.forget) {
            if let Some(own) = own_of(path)? {
                if edit.forget.contains(path) && own.value(profile).is_none() {
                    notes.push(Notice::info(
                        text("switch.settings.not_managed").arg("path", path),
                    ));
                }
                own.set(profile, None)?;
            }
        }

        for (path, value) in edit
            .set
            .iter()
            .filter(|(path, _)| !is_own_setting_path(path))
        {
            let key = snapshot.as_ref().and_then(|s| {
                s.key(path).cloned().or_else(|| {
                    s.feature_for_path(path)
                        .filter(|f| &f.config_path == path)
                        .map(|_| CatalogKey::new(path.clone(), SettingKind::Boolean))
                })
            });
            match (&key, snapshot.is_some()) {
                (Some(k), _) => {
                    if let Err(expected) = validate_value(k, value) {
                        if !edit.force {
                            return Err(Error::invalid(format!(
                                "{path}: expected {expected}, got {value}"
                            )));
                        }
                        notes.push(Notice::warning(
                            text("switch.settings.forced_value")
                                .arg("path", path)
                                .arg("expected", &expected),
                        ));
                    }
                }
                (None, true) if !edit.force => {
                    return Err(Error::invalid(format!(
                        "{path} is not a Codex setting of this Codex version (use --force to store it anyway)"
                    )));
                }
                (None, _) => notes.push(Notice::warning(
                    text("switch.settings.unknown_key").arg("path", path),
                )),
            }
            // Every other Codex reading this home must accept the value too:
            // the settings plan skips it for that home otherwise.
            for c in consumers
                .iter()
                .filter(|c| c.version.is_some() && c.version != version)
            {
                if let Some(other) = d.catalog.snapshot(c.version.as_ref())
                    && let Some(k) = other.key(path)
                    && let Err(expected) = validate_value(k, value)
                {
                    notes.push(Notice::warning(
                        text("switch.settings.value_not_for_consumer")
                            .arg("path", path)
                            .arg("consumer", consumer_text(c))
                            .arg("expected", &expected),
                    ));
                }
            }
            settings.set(path, value.clone())?;
            for s in key_support(path, &consumers, d.catalog.as_ref()) {
                if !s.support.may_apply() {
                    notes.push(Notice::info(
                        text("switch.settings.not_supported")
                            .arg("path", path)
                            .arg("consumer", &s.label)
                            .arg_text("support", s.support.text()),
                    ));
                }
            }
        }
        for path in edit.reset.iter().filter(|p| !is_own_setting_path(p)) {
            settings.unset(path)?;
        }
        for path in edit.forget.iter().filter(|p| !is_own_setting_path(p)) {
            if settings.forget(path).is_none() {
                notes.push(Notice::info(
                    text("switch.settings.not_managed").arg("path", path),
                ));
            }
        }
        if !edit.accept_migrations.is_empty() {
            let local = TargetId::local();
            let input = HomeInput::new(&local, &consumers, d.catalog.as_ref())
                .config_toml(bytes.as_deref())
                .owned_paths(&owned);
            let offered = find_migrations(&settings, &input);
            let accepted: Vec<_> = offered
                .into_iter()
                .filter(|m| edit.accept_migrations.contains(&m.legacy_path))
                .collect();
            for legacy in &edit.accept_migrations {
                if !accepted.iter().any(|m| &m.legacy_path == legacy) {
                    return Err(Error::NotFound {
                        what: format!("a migration offered for {legacy}"),
                    });
                }
            }
            apply_migrations(&mut settings, &accepted)?;
        }
        profile.codex_settings = settings;
        let saved = profile.clone();
        d.profiles.save(&set).await?;
        Ok(SettingsEditReport {
            profile: saved,
            notes,
        })
    }
}

/// "ChatGPT app 0.162.0" / "CLI": a consumer for messages.
fn consumer_text(c: &superba_core::SettingsConsumer) -> String {
    match &c.version {
        Some(v) => format!("{} {v}", c.label),
        None => c.label.clone(),
    }
}
