#![allow(missing_docs)]

use serde_json::json;
use superba_core::*;

macro_rules! json_round_trip {
    ($ty:ty, $value:expr) => {{
        let original: $ty = $value;
        let encoded = serde_json::to_value(&original).unwrap();
        let decoded = serde_json::from_value::<$ty>(encoded.clone()).unwrap();
        assert_eq!(decoded, original);
        encoded
    }};
}

#[test]
fn profile_round_trip_preserves_optional_model_url_and_key_reference() {
    let profile = Profile {
        model_overrides: Default::default(),
        model_picker: Default::default(),
        compaction: Default::default(),
        anthropic: None,
        model_source: None,
        persistent_limit: Default::default(),
        video_tools: false,
        websocket_off: false,
        id: "work".into(),
        name: "Work profile".into(),
        builtin: None,
        site_id: "compatible".into(),
        line_id: Some("primary".into()),
        backup_lines: vec!["backup".into()],
        disabled_lines: Default::default(),
        auth_mode: AuthMode::ApiKey,
        key_ref: Some(KeyRef::Env {
            var: "TEST_API_KEY".into(),
        }),
        base_url_override: Some("https://compatible.example/v1".parse().unwrap()),
        model: ModelDefaults {
            auto_compact: None,
            context_window: None,
            speed: None,
            model: Some("test-model".into()),
            reasoning_effort: Some("high".into()),
        },
        codex_settings: CodexSettings::krill_recommended(),
    };
    let encoded = json_round_trip!(Profile, profile);
    assert!(encoded.get("auth").is_none());
    assert_eq!(encoded["backup_lines"], json!(["backup"]));
    assert_eq!(encoded["codex_settings"]["web_search"], "live");
    assert_eq!(encoded["id"], "work");
    assert_eq!(encoded["auth_mode"], "apikey");
    assert_eq!(
        encoded["key_ref"],
        json!({"kind":"env", "var":"TEST_API_KEY"})
    );
    assert_eq!(
        encoded["base_url_override"],
        "https://compatible.example/v1"
    );
    assert_eq!(
        encoded["model"],
        json!({"model":"test-model", "reasoning_effort":"high"})
    );
}

#[test]
fn minimal_profile_deserialization_supplies_documented_defaults() {
    let profile: Profile = serde_json::from_value(json!({
        "id":"minimal", "name":"Minimal", "site_id":"krill", "auth_mode":"pat"
    }))
    .unwrap();
    assert!(!profile.is_builtin());
    assert_eq!(profile.line_id, None);
    assert_eq!(profile.key_ref, None);
    assert_eq!(profile.base_url_override, None);
    assert_eq!(profile.model, ModelDefaults::default());
    assert_eq!(profile.auth_mode, AuthMode::ApiKey);
    assert!(profile.backup_lines.is_empty());
    assert!(profile.codex_settings.is_empty());
}

#[test]
fn the_persistent_time_limit_round_trips_and_is_left_out_when_unset() {
    let mut profile: Profile = serde_json::from_value(json!({
        "id":"work", "name":"Work", "site_id":"krill", "auth_mode":"apikey"
    }))
    .unwrap();
    assert!(profile.persistent_limit.is_default());
    assert!(
        serde_json::to_value(&profile)
            .unwrap()
            .get("persistent_limit")
            .is_none()
    );
    profile.persistent_limit = PersistentLimit {
        hours: Some(48),
        renew: Some(false),
    };
    let encoded = json_round_trip!(Profile, profile.clone());
    assert_eq!(
        encoded["persistent_limit"],
        json!({"hours": 48, "renew": false})
    );
    // Only the hours: renewal stays on (upstream's behaviour).
    let only_hours: Profile = serde_json::from_value(json!({
        "id":"work", "name":"Work", "site_id":"krill", "auth_mode":"apikey",
        "persistent_limit": {"hours": 6}
    }))
    .unwrap();
    assert_eq!(only_hours.persistent_limit.hours, Some(6));
    assert!(only_hours.persistent_limit.renews());
}

#[test]
fn a_model_specs_time_budget_round_trips_and_older_specs_still_parse() {
    let budget = PersistentTurnBudget {
        instructions: "Use your 24-hour time budget fully.".into(),
        deadline_template: "The task deadline is {{ deadline }}.".into(),
        budget_seconds: 86_400,
        refresh_interval_seconds: Some(43_200),
        source: Some("openai/codex rust-v0.177.2: codex-rs/models-manager/models.json".into()),
    };
    let spec = ModelSpec {
        persistent_turn_budget: Some(budget.clone()),
        ..ModelSpec::new("gpt-6.3-astra")
    };
    let encoded = json_round_trip!(ModelSpec, spec);
    assert_eq!(encoded["persistent_turn_budget"]["budget_seconds"], 86_400);
    // Codex gets the four upstream fields, never Superba's provenance.
    assert_eq!(
        budget.to_codex_value(),
        json!({
            "instructions": "Use your 24-hour time budget fully.",
            "deadline_template": "The task deadline is {{ deadline }}.",
            "budget_seconds": 86_400,
            "refresh_interval_seconds": 43_200
        })
    );
    let old: ModelSpec = serde_json::from_value(json!({"slug": "gpt-6.2-sol"})).unwrap();
    assert_eq!(old.persistent_turn_budget, None);
    assert!(
        serde_json::to_value(&old)
            .unwrap()
            .get("persistent_turn_budget")
            .is_none()
    );
}

#[test]
fn default_profile_set_round_trips_with_builtins_and_settings() {
    let set = ProfileSet::default();
    assert_eq!(set.schema, PROFILE_SET_SCHEMA);
    assert_eq!(set.profiles, catalog::builtin_profiles());
    assert!(set.custom_sites.is_empty());
    assert_eq!(set.last_selected, None);
    assert_eq!(set.settings, Settings::default());
    assert_eq!(
        set.profile(&"original".into()).unwrap().builtin,
        Some(BuiltinProfile::Original)
    );
    assert_eq!(
        set.profile(&"official".into()).unwrap().builtin,
        Some(BuiltinProfile::Official)
    );
    assert!(set.profile(&"absent".into()).is_none());
    json_round_trip!(ProfileSet, set);
}

#[test]
fn key_references_round_trip_with_kind_tags_and_no_key_material() {
    for (reference, expected) in [
        (
            KeyRef::Keyring {
                service: "superba".into(),
                account: "profile:work".into(),
            },
            json!({"kind":"keyring", "service":"superba", "account":"profile:work"}),
        ),
        (
            KeyRef::File {
                path: "/fixtures/secrets/work".into(),
            },
            json!({"kind":"file", "path":"/fixtures/secrets/work"}),
        ),
        (
            KeyRef::Env {
                var: "API_KEY".into(),
            },
            json!({"kind":"env", "var":"API_KEY"}),
        ),
    ] {
        assert_eq!(json_round_trip!(KeyRef, reference), expected);
    }
    assert!(serde_json::from_value::<KeyRef>(json!({"kind":"unknown"})).is_err());
}

#[test]
fn auth_mode_wire_names_are_apikey_and_chatgpt() {
    for (mode, name) in [
        (AuthMode::ApiKey, "apikey"),
        (AuthMode::OfficialChatGpt, "chatgpt"),
    ] {
        assert_eq!(json_round_trip!(AuthMode, mode), json!(name));
    }
    // The former PAT mode reads as an API key (user bug 139).
    assert_eq!(
        serde_json::from_value::<AuthMode>(json!("pat")).unwrap(),
        AuthMode::ApiKey
    );
    for name in ["api_key", "official_chat_gpt", "PAT"] {
        assert!(serde_json::from_value::<AuthMode>(json!(name)).is_err());
    }
}

#[test]
fn switch_profile_request_round_trips_with_local_defaults() {
    let request = SwitchRequest::profile("work".into());
    assert_eq!(request.targets, TargetSelection::default());
    assert!(request.targets.local);
    assert!(request.targets.remotes.is_empty());
    let encoded = json_round_trip!(SwitchRequest, request);
    assert_eq!(
        encoded,
        json!({
            "intent": {"kind":"profile", "profile_id":"work", "line_id":null, "auth_mode":null},
            "targets": {"local":true, "remotes":[]},
            "model_override":null, "legacy_sessions":null, "take_over_foreign_env":null,
            "accept_unknown_versions":false, "key_resolutions":{}, "accept_shared_home":false,
            "migration_exclude":[]
        })
    );
    let minimal: SwitchRequest =
        serde_json::from_value(json!({"intent":{"kind":"profile", "profile_id":"work"}})).unwrap();
    assert_eq!(minimal, SwitchRequest::profile("work".into()));
}

#[test]
fn every_restart_kind_round_trips_with_its_discriminator_and_payload() {
    for (restart, expected) in [
        (
            RestartKind::Blocked {
                reasons: vec![BlockReason::MissingKey],
            },
            json!({"kind":"blocked", "reasons":[{"kind":"missing_key"}]}),
        ),
        (RestartKind::None, json!({"kind":"none"})),
        (
            RestartKind::AppServerHot {
                host_id: "local".into(),
                kill_remote: false,
            },
            json!({"kind":"app_server_hot", "host_id":"local", "kill_remote":false}),
        ),
        (
            RestartKind::AppServerHot {
                host_id: "host-1".into(),
                kill_remote: true,
            },
            json!({"kind":"app_server_hot", "host_id":"host-1", "kill_remote":true}),
        ),
        (
            RestartKind::FullAppRestart {
                reason: FullRestartReason::NoCdp,
            },
            json!({"kind":"full_app_restart", "reason":"no_cdp"}),
        ),
        (RestartKind::NextLaunch, json!({"kind":"next_launch"})),
        (RestartKind::DaemonRestart, json!({"kind":"daemon_restart"})),
    ] {
        assert_eq!(json_round_trip!(RestartKind, restart), expected);
    }
}

#[test]
fn line_capabilities_round_trip_with_checks_and_localized_details() {
    let caps = LineCaps {
        site_id: "krill".into(),
        line_id: "overseas".into(),
        checked_at: Timestamp(1_792_139_400_123),
        reachable: true,
        latency_ms: Some(42),
        apikey_ok: true,
        codex_path: Some(CodexPath::CodexV1),
        blocked_by_edge: true,
        key_access: Some(KeyAccess::Unknown {
            status: Some(502),
            message: "gateway".into(),
        }),
        checks: vec![EndpointCheck {
            endpoint: ProbeEndpoint::WhamAccountsCheck,
            status: Some(200),
            latency_ms: Some(41),
            ok: false,
            edge_blocked: true,
            detail: Some("empty response".into()),
        }],
        detail: Some(
            LocalizedText::new("test.probe", "Probe took {latency} ms").arg("latency", 42),
        ),
    };
    let encoded = json_round_trip!(LineCaps, caps);
    assert_eq!(encoded["checked_at"], 1_792_139_400_123_i64);
    assert_eq!(encoded["codex_path"], "codex_v1");
    assert_eq!(encoded["key_access"]["kind"], "unknown");
    assert_eq!(encoded["checks"][0]["endpoint"], "wham_accounts_check");
    assert_eq!(encoded["detail"]["args"], json!([["latency", "42"]]));
}

#[test]
fn overview_round_trips_nested_app_cli_remote_account_and_notice_values() {
    let overview = Overview {
        generated_at: Timestamp(1_234),
        codex_home: "/fixtures/codex".into(),
        active: Some(ActiveState {
            profile_id: Some("work".into()),
            site_id: Some("krill".into()),
            line_id: Some("overseas".into()),
            auth_mode: Some(AuthMode::ApiKey),
            generation: 7,
            applied_at: Timestamp(1_000),
        }),
        config: None,
        app: AppOverview {
            installs: vec![AppInstall {
                id: "codex-app".into(),
                variant: AppVariant::Codex,
                path: "/fixtures/app".into(),
                executable: "/fixtures/app/bin/codex".into(),
                app_version: Some("26.1013".into()),
                bundled_codex: Some("/fixtures/app/bin/codex-cli".into()),
                bundled_codex_version: Some(CodexVersion::parse("0.162.0-alpha.17.2").unwrap()),
            }],
            session: Some(AppSession {
                app_server_exe: None,
                install_id: Some("codex-app".into()),
                main_pid: 100,
                started_at: Some(Timestamp(900)),
                executable: Some("/fixtures/app/bin/codex".into()),
                cdp: Some(CdpEndpoint {
                    port: 8123,
                    owner_verified: true,
                }),
                launched_by_us: true,
                authapi_env: EnvObservation::Present("https://api.kbsfdxc.net".into()),
                home_override: None,
                codex_home: None,
            }),
            hot_switch: HotSwitchStatus::Ready,
        },
        cli: CliOverview {
            binaries: vec![CodexBinary {
                path: "/fixtures/bin/codex".into(),
                version: Some(CodexVersion::new(0, 162, 0)),
                source: InstallSource::Npm,
                path_rank: Some(0),
            }],
            processes: vec![ProcessInfo {
                pid: 200,
                ppid: Some(1),
                kind: CodexProcessKind::CliTui,
                exe: Some("/fixtures/bin/codex".into()),
                cmdline: vec!["codex".into()],
                started_at: Some(Timestamp(500)),
                authapi_env: EnvObservation::Absent,
                codex_home: None,
                stale: true,
                ide: None,
                cwd: None,
            }],
        },
        remotes: vec![RemoteOverview {
            host: RemoteHost {
                target_id: TargetId::remote("build"),
                label: "Build host".into(),
                host_id: Some("build".into()),
                kind: superba_core::HostKind::Ssh,
                ssh: SshEndpoint {
                    alias: Some("builder".into()),
                    ..SshEndpoint::default()
                },
                sources: vec![HostSource::GlobalState, HostSource::SshConfig],
                connected: Some(false),
                wsl: None,
            },
            state: None,
            error: Some(Error::Ssh {
                host: "builder".into(),
                message: "offline".into(),
            }),
        }],
        account: Some(AccountSummary {
            display_name: Some("Test user".into()),
            key_last4: Some("abcd".into()),
            balance: Some("12.34".into()),
            currency: Some("USD".into()),
            usage: vec![UsageWindow {
                label: "daily".into(),
                used_percent: Some(12.5),
                resets_at: Some(Timestamp(2_000)),
            }],
            ..AccountSummary::default()
        }),
        baseline_captured: true,
        claude_routed: false,
        router_base_url: None,
        lost_projects: None,
        baseline_at: Some(Timestamp::from_millis(1_760_000_000_000)),
        login_stash: Some(superba_core::LoginStashInfo {
            stashed_at: Timestamp::from_millis(1_760_000_000_000),
            last_refresh: None,
            id_token_exp: None,
            email: Some("someone@example.com".into()),
            account_id: None,
            plan_type: None,
            added_at: None,
        }),
        chatgpt_accounts: Vec::new(),
        runtime: Some(RuntimeView {
            checked_at: Timestamp(1_234),
            written: None,
            consumers: vec![ConsumerRuntime {
                role: ConsumerRole::IdeExtension {
                    ide: Some(IdeKind::VsCode),
                },
                pid: 77,
                core_pid: None,
                started_at: Some(Timestamp(900)),
                codex_home: Some("/fixtures/codex".into()),
                cwd: Some("/work".into()),
                exe: None,
                cmdline: vec!["codex".into(), "app-server".into()],
                effect: RuntimeEffect::Previous {
                    running: RunningGeneration {
                        generation: Some(6),
                        profile_id: Some("official".into()),
                        site_kind: Some(SiteKind::Official),
                        applied_at: Some(Timestamp(500)),
                    },
                },
                busy: BusyState::Idle,
                advice: RestartAdvice::ReloadIde {
                    ide: Some(IdeKind::VsCode),
                },
                can_stop: true,
            }],
            busy_checked: true,
            edited: None,
        }),
        notices: vec![Notice::warning(
            LocalizedText::new("test.stale", "{count} old process").arg("count", 1),
        )],
        external: Some(superba_core::ExternalChange {
            codex_home: "/fixtures/codex".into(),
            keys: vec![superba_core::KeyChange {
                path: "model_provider".into(),
                before: Some("\"openai\"".into()),
                after: Some("\"custom\"".into()),
            }],
            auth: Some(superba_core::AuthDrift {
                written: AuthShape::Pat {
                    key_last4: "1111".into(),
                },
                live: AuthShape::Missing,
            }),
            env: Vec::new(),
            source: superba_core::ChangeSource::CcSwitch {
                provider: Some("Kimi".into()),
            },
            evidence: vec![LocalizedText::new("ownership.evidence.login", "x")],
            fingerprint: "abc".into(),
        }),
    };
    let encoded = json_round_trip!(Overview, overview);
    assert_eq!(encoded["external"]["source"]["kind"], "cc_switch");
    assert_eq!(encoded["external"]["source"]["provider"], "Kimi");
    assert_eq!(encoded["external"]["auth"]["live"]["kind"], "missing");
    assert_eq!(encoded["active"]["auth_mode"], "apikey");
    assert_eq!(
        encoded["app"]["installs"][0]["bundled_codex_version"],
        "0.162.0-alpha.17.2"
    );
    assert_eq!(encoded["app"]["session"]["authapi_env"]["kind"], "present");
    assert_eq!(encoded["remotes"][0]["host"]["target_id"], "ssh:build");
    assert_eq!(encoded["remotes"][0]["error"]["code"], "ssh");
    assert_eq!(encoded["account"]["balance"], "12.34");
}

#[test]
fn file_write_serialization_excludes_secret_contents() {
    // FileChange is serialize-only: a deserialized Write could not carry its contents.
    let change = FileChange::Write {
        sha256: "test-hash".into(),
        contents: SecretBytes::new(b"private-auth-token".to_vec()),
    };
    let encoded = serde_json::to_value(&change).unwrap();
    assert_eq!(encoded, json!({"kind":"write", "sha256":"test-hash"}));
    let serialized = serde_json::to_string(&change).unwrap();
    assert!(!serialized.contains("contents"));
    assert!(!serialized.contains("private-auth-token"));
    assert_eq!(
        serde_json::to_value(FileChange::Unchanged).unwrap(),
        json!({"kind":"unchanged"})
    );
    assert_eq!(
        serde_json::to_value(FileChange::Remove).unwrap(),
        json!({"kind":"remove"})
    );
}

#[test]
fn the_window_choices_persist_and_stay_out_of_a_default_file() {
    // Item 70: what closing the window does, and starting in the tray.
    let default = serde_json::to_value(Settings::default()).unwrap();
    assert!(
        default.get("close_action").is_none(),
        "unset: asked on the first close"
    );
    assert!(default.get("start_in_tray").is_none());
    for (action, text) in [(CloseAction::Quit, "quit"), (CloseAction::Tray, "tray")] {
        let settings = Settings {
            close_action: Some(action),
            start_in_tray: true,
            ..Settings::default()
        };
        let value = serde_json::to_value(&settings).unwrap();
        assert_eq!(value["close_action"], text);
        assert_eq!(value["start_in_tray"], true);
        assert_eq!(serde_json::from_value::<Settings>(value).unwrap(), settings);
    }
    let old: Settings = serde_json::from_value(json!({"countdown_secs": 3})).unwrap();
    assert_eq!(old.close_action, None);
    assert!(!old.start_in_tray);
    assert!(serde_json::from_value::<Settings>(json!({"close_action": "minimize"})).is_err());
}

#[test]
fn forced_predictions_are_on_unless_turned_off() {
    let default = serde_json::to_value(Settings::default()).unwrap();
    assert!(default.get("app_predictions").is_none());
    let old: Settings = serde_json::from_value(json!({"countdown_secs": 3})).unwrap();
    assert!(old.app_predictions);
    let off = Settings {
        app_predictions: false,
        ..Settings::default()
    };
    let value = serde_json::to_value(&off).unwrap();
    assert_eq!(value["app_predictions"], false);
    assert_eq!(serde_json::from_value::<Settings>(value).unwrap(), off);
}

#[test]
fn the_app_location_is_unset_unless_chosen_and_round_trips() {
    let default = serde_json::to_value(Settings::default()).unwrap();
    assert!(default.get("app_location").is_none());
    // A file written before the setting existed.
    let old: Settings = serde_json::from_value(json!({
        "countdown_secs": 3,
        "preferred_app_id": "path:/opt/ChatGPT"
    }))
    .unwrap();
    assert_eq!(old.app_location, None);
    assert_eq!(old.preferred_app_id.as_deref(), Some("path:/opt/ChatGPT"));
    let set = Settings {
        app_location: Some(std::path::PathBuf::from("D:\\Apps\\ChatGPT")),
        ..Settings::default()
    };
    let value = serde_json::to_value(&set).unwrap();
    assert_eq!(value["app_location"], "D:\\Apps\\ChatGPT");
    assert_eq!(serde_json::from_value::<Settings>(value).unwrap(), set);
    let null: Settings = serde_json::from_value(json!({ "app_location": null })).unwrap();
    assert_eq!(null.app_location, None);
}

#[test]
fn app_location_checks_serialize_with_a_status_and_tell_usable_ones() {
    let install = AppInstall {
        id: "path:D:\\Apps\\ChatGPT".into(),
        variant: AppVariant::ChatGpt,
        path: "D:\\Apps\\ChatGPT".into(),
        executable: "D:\\Apps\\ChatGPT\\ChatGPT.exe".into(),
        app_version: Some("26.1013.40934".into()),
        bundled_codex: Some("D:\\Apps\\ChatGPT\\resources\\codex.exe".into()),
        bundled_codex_version: Some(CodexVersion::parse("0.130.0").unwrap()),
    };
    let found = AppLocationCheck::Install {
        install: install.clone(),
    };
    let value = json_round_trip!(AppLocationCheck, found.clone());
    assert_eq!(value["status"], "install");
    assert!(found.usable());
    let text = found.text(&install.path).render_fallback();
    assert!(
        text.contains("26.1013.40934") && text.contains("0.130.0"),
        "{text}"
    );
    let bare = AppLocationCheck::NoBundledCodex {
        install: AppInstall {
            bundled_codex: None,
            bundled_codex_version: None,
            ..install.clone()
        },
    };
    assert!(bare.usable());
    assert_eq!(bare.text(&install.path).key, "app_location.no_codex");
    for check in [AppLocationCheck::Missing, AppLocationCheck::NotAnApp] {
        assert!(!check.usable());
        assert!(check.install().is_none());
        json_round_trip!(AppLocationCheck, check);
    }
    assert_eq!(
        serde_json::to_value(AppLocationCheck::NotAnApp).unwrap(),
        json!({ "status": "not_an_app" })
    );
    // A folder of the Store app's package is never a location to save.
    let store = AppLocationCheck::StorePackage {
        family: "OpenAI.Codex_2p2nqsd0c76g0".into(),
    };
    assert!(!store.usable());
    assert!(store.install().is_none());
    let value = json_round_trip!(AppLocationCheck, store.clone());
    assert_eq!(value["status"], "store_package");
    let text = store.text(std::path::Path::new(
        "C:\\Program Files\\WindowsApps\\OpenAI.Codex_26.1103.4239.0_x64__2p2nqsd0c76g0",
    ));
    assert_eq!(text.key, "app_location.store_package");
    assert!(
        text.render_fallback()
            .contains("OpenAI.Codex_2p2nqsd0c76g0")
    );
}

#[test]
fn the_app_speed_menu_is_on_unless_turned_off() {
    let default = serde_json::to_value(Settings::default()).unwrap();
    assert!(default.get("app_speed_menu").is_none());
    let old: Settings = serde_json::from_value(json!({"countdown_secs": 3})).unwrap();
    assert!(old.app_speed_menu);
    let off = Settings {
        app_speed_menu: false,
        ..Settings::default()
    };
    let value = serde_json::to_value(&off).unwrap();
    assert_eq!(value["app_speed_menu"], false);
    assert_eq!(serde_json::from_value::<Settings>(value).unwrap(), off);
}

#[test]
fn the_app_language_is_auto_and_the_features_on_unless_changed() {
    use superba_core::{AppLanguage, LaunchLanguage, Locale};
    let default = serde_json::to_value(Settings::default()).unwrap();
    assert!(default.get("app_language").is_none());
    assert!(default.get("app_features").is_none());
    let old: Settings = serde_json::from_value(json!({"countdown_secs": 3})).unwrap();
    assert_eq!(old.app_language, AppLanguage::Auto);
    assert!(old.app_features);
    for (choice, code) in [
        (AppLanguage::ZhCn, "zh-CN"),
        (AppLanguage::En, "en"),
        (AppLanguage::App, "app"),
    ] {
        let set = Settings {
            app_language: choice,
            app_features: false,
            ..Settings::default()
        };
        let value = serde_json::to_value(&set).unwrap();
        assert_eq!(value["app_language"], code);
        assert_eq!(value["app_features"], false);
        assert_eq!(serde_json::from_value::<Settings>(value).unwrap(), set);
        assert_eq!(choice.code(), code);
        assert_eq!(AppLanguage::parse(code), Some(choice));
    }
    assert_eq!(AppLanguage::parse(" ZH_cn "), Some(AppLanguage::ZhCn));
    assert_eq!(AppLanguage::parse("zh"), Some(AppLanguage::ZhCn));
    assert_eq!(AppLanguage::parse("AUTO"), Some(AppLanguage::Auto));
    assert_eq!(AppLanguage::parse("ja"), None);
    // What a launch asks for, with Superba's own language.
    assert_eq!(
        AppLanguage::Auto.for_launch(Locale::ZhCn),
        LaunchLanguage::Locale(Locale::ZhCn)
    );
    assert_eq!(
        AppLanguage::Auto.for_launch(Locale::En),
        LaunchLanguage::Detect
    );
    assert_eq!(
        AppLanguage::En.for_launch(Locale::ZhCn),
        LaunchLanguage::Locale(Locale::En)
    );
    assert_eq!(
        AppLanguage::App.for_launch(Locale::ZhCn),
        LaunchLanguage::Unchanged
    );
    assert_eq!(
        LaunchLanguage::Locale(Locale::ZhCn).app_locale(),
        Some("zh-CN")
    );
    assert_eq!(
        LaunchLanguage::Locale(Locale::En).app_locale(),
        Some("en-US")
    );
    assert_eq!(LaunchLanguage::Detect.app_locale(), None);
    // Launch options of an older peer have neither.
    let launch: superba_core::LaunchOptions = serde_json::from_value(json!({})).unwrap();
    assert_eq!(launch.language, LaunchLanguage::Unchanged);
    assert!(!launch.features);
    let value = serde_json::to_value(superba_core::LaunchOptions {
        language: LaunchLanguage::Locale(Locale::ZhCn),
        features: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(value["language"], json!({"locale": "zh-CN"}));
    assert_eq!(value["features"], true);
}

#[test]
fn empty_settings_deserialize_to_defaults_and_partial_settings_preserve_other_defaults() {
    let settings: Settings = serde_json::from_str("{}").unwrap();
    // A file without the bug 137 marker has not been migrated yet, while a new
    // set needs no migration (remove after alpha.14+N).
    assert!(!settings.analytics_preset_dropped);
    assert!(Settings::default().analytics_preset_dropped);
    // The same for the bug 144 marker (remove after alpha.17+N).
    assert!(!settings.features_preset_dropped);
    assert!(Settings::default().features_preset_dropped);
    assert_eq!(
        settings,
        Settings {
            analytics_preset_dropped: false,
            features_preset_dropped: false,
            ..Settings::default()
        }
    );
    assert_eq!(settings.countdown_secs, 5);
    assert_eq!(settings.default_auth_mode, AuthMode::ApiKey);
    assert_eq!(settings.theme, Theme::System);
    assert_eq!(settings.locale, None);
    assert!(settings.auto_probe);
    assert!(!settings.safe_mode);
    assert_eq!(settings.close_action, None);
    assert!(!settings.start_in_tray);
    let partial: Settings =
        serde_json::from_value(json!({"locale":"zh-CN", "safe_mode":true, "countdown_secs":0}))
            .unwrap();
    assert_eq!(
        partial,
        Settings {
            locale: Some(Locale::ZhCn),
            safe_mode: true,
            countdown_secs: 0,
            analytics_preset_dropped: false,
            features_preset_dropped: false,
            ..Settings::default()
        }
    );
    json_round_trip!(Settings, partial);
}

#[test]
fn timestamps_serialize_as_signed_millisecond_integers() {
    for millis in [0, -1, 1_792_139_400_123] {
        assert_eq!(
            json_round_trip!(Timestamp, Timestamp(millis)),
            json!(millis)
        );
    }
}

#[test]
fn disabled_lines_round_trip_and_default_to_none() {
    let mut profile: Profile = serde_json::from_value(json!({
        "id":"k", "name":"K", "site_id":"krill", "auth_mode":"apikey",
        "line_id":"overseas", "backup_lines":["cn_fast"]
    }))
    .unwrap();
    assert!(profile.disabled_lines.is_empty(), "old profiles load");
    let plain = serde_json::to_value(&profile).unwrap();
    assert!(plain.get("disabled_lines").is_none(), "omitted when empty");
    profile.disabled_lines.insert("cdn".into());
    let encoded = json_round_trip!(Profile, profile);
    assert_eq!(encoded["disabled_lines"], json!(["cdn"]));
    assert_eq!(encoded["line_id"], "overseas", "the order is kept apart");
}
