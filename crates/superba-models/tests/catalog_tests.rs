//! `build_catalog` against real Codex dumps.
//!
//! Fixtures (`tests/fixtures/`): `bundled-<version>.json` is the output of
//! `codex debug models --bundled` of the public npm builds of Codex 0.140.0, 0.150.1,
//! 0.162.0-alpha.17.2 (the desktop app's bundled build; 0.163.0-alpha.10.2
//! prints the same bytes) and 0.177.1, and of the GitHub release binary of
//! 0.177.4 (the first stable release bundling gpt-6.3-astra), with every string
//! longer than 240 characters (the model instructions) replaced by a
//! placeholder; 0.177.4 keeps persistent mode's budget instructions whole. `native-upstream.json` is a
//! Codex-native `/models` answer built from the 0.162 dump the way relays answer
//! (listed models only, extra back-compat fields, `ultrafast` on gpt-6-astra).
//! `golden/` holds generated entries; `SUPERBA_BLESS=1` rewrites them.

use std::collections::BTreeMap;
use std::path::PathBuf;

use pretty_assertions::assert_eq;
use serde_json::Value;
use superba_core::{
    CodexVersion, Error, ModelOverride, ModelSpec, PersistentLimit, ReasoningLevel,
    ServiceTierSpec, SpeedTier,
};
use superba_models::*;

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(fixture_path(name)).unwrap()
}

fn v(s: &str) -> CodexVersion {
    CodexVersion::parse(s).unwrap()
}

fn bundled(version: &str) -> BundledCatalog {
    let mut b = parse_bundled(&fixture(&format!("bundled-{version}.json"))).unwrap();
    b.codex_version = Some(v(version));
    b
}

fn native() -> Vec<ModelSpec> {
    let value: Value = serde_json::from_slice(&fixture("native-upstream.json")).unwrap();
    value["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| ModelSpec::from_codex_entry(e).unwrap())
        .collect()
}

const PROMPT: &str = "You are a coding agent (generic instructions for tests).";

struct Case {
    consumer: CodexVersion,
    template: BundledCatalog,
    source: CatalogSource,
    feed: Vec<ModelSpec>,
    overrides: BTreeMap<String, ModelOverride>,
    speed: SpeedTier,
    suffix: bool,
    model: Option<String>,
    prompt: Option<&'static str>,
    persistent: PersistentLimit,
}

impl Case {
    fn new(version: &str, source: CatalogSource) -> Self {
        Self {
            consumer: v(version),
            template: bundled(version),
            source,
            feed: Vec::new(),
            overrides: BTreeMap::new(),
            speed: SpeedTier::Standard,
            suffix: false,
            model: None,
            prompt: Some(PROMPT),
            persistent: PersistentLimit::default(),
        }
    }

    fn build(&self) -> superba_core::Result<CatalogFile> {
        build_catalog(&CatalogInput {
            consumer: self.consumer.clone(),
            template: &self.template,
            source: self.source.clone(),
            feed: &self.feed,
            prompt: self.prompt,
            overrides: &self.overrides,
            speed: self.speed,
            tier_model_suffix: self.suffix,
            model: self.model.as_deref(),
            persistent: self.persistent,
        })
    }
}

fn models(file: &CatalogFile) -> Vec<Value> {
    let v: Value = serde_json::from_slice(&file.bytes).unwrap();
    v["models"].as_array().unwrap().clone()
}

fn entry(file: &CatalogFile, slug: &str) -> Value {
    models(file)
        .into_iter()
        .find(|m| m["slug"] == slug)
        .unwrap_or_else(|| panic!("{slug} not in {:?}", file.slugs))
}

fn tier_ids(e: &Value) -> Vec<String> {
    e["service_tiers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_owned())
        .collect()
}

fn note_keys(file: &CatalogFile) -> Vec<String> {
    file.notes.iter().map(|n| n.text.key.clone()).collect()
}

fn acme() -> ModelSpec {
    ModelSpec {
        context_window: Some(128_000),
        reasoning_levels: vec![
            ReasoningLevel {
                effort: "low".into(),
                description: None,
            },
            ReasoningLevel {
                effort: "high".into(),
                description: Some("Deeper".into()),
            },
        ],
        default_reasoning_level: Some("high".into()),
        ..ModelSpec::new("acme-coder")
    }
}

// ---------------------------------------------------------------------------

#[test]
fn parse_bundled_reads_every_supported_version() {
    for (ver, count) in [("0.140.0", 6), ("0.150.1", 10), ("0.162.0-alpha.17.2", 11)] {
        let b = bundled(ver);
        assert_eq!(b.entries.len(), count, "{ver}");
        for f in required_fields(&v(ver)) {
            assert!(b.required_fields.iter().any(|x| x == f), "{ver}: {f}");
        }
    }
    let old = bundled("0.140.0");
    assert!(
        old.required_fields
            .contains(&"supports_reasoning_summaries".to_owned())
    );
    let new = bundled("0.162.0-alpha.17.2");
    assert!(
        !new.required_fields
            .contains(&"supports_reasoning_summaries".to_owned())
    );
}

#[test]
fn parse_bundled_skips_a_warning_line_and_rejects_empty_or_garbage() {
    let out =
        b"WARNING: something\n{\"models\":[{\"slug\":\"a\",\"x\":1},{\"slug\":\"a\"},{\"y\":2}]}\n";
    let b = parse_bundled(out).unwrap();
    assert_eq!(b.entries.len(), 1);
    assert_eq!(b.required_fields, ["slug", "x"]);
    assert!(parse_bundled(b"{\"models\":[]}").is_err());
    assert!(parse_bundled(b"Error: no").is_err());
    assert!(parse_bundled(b"{\"other\":1}").is_err());
    assert_eq!(
        parse_bundled(b"[{\"slug\":\"b\"}]").unwrap().entries.len(),
        1
    );
}

#[test]
fn required_fields_follow_the_codex_source() {
    let has = |ver: &str, f: &str| required_fields(&v(ver)).contains(&f);
    assert!(has("0.140.0", "supports_reasoning_summaries"));
    assert!(has("0.140.0", "base_instructions"));
    assert!(has("0.140.0", "supports_parallel_tool_calls"));
    assert!(!has("0.145.0", "supports_reasoning_summaries"));
    assert!(has("0.146.0", "base_instructions"));
    assert!(!has("0.147.0", "base_instructions"));
    assert!(has("0.147.0", "supports_parallel_tool_calls"));
    assert!(!has("0.148.0", "supports_parallel_tool_calls"));
    for f in [
        "slug",
        "display_name",
        "truncation_policy",
        "experimental_supported_tools",
    ] {
        assert!(has("0.163.0", f));
    }
}

#[test]
fn a_template_from_another_version_is_rejected_before_anything_is_built() {
    // The 0.162 dump as the template of a 0.140 consumer: refused by version.
    let mut case = Case::new("0.140.0", CatalogSource::Bundled);
    case.template = bundled("0.162.0-alpha.17.2");
    let err = case.build().unwrap_err();
    assert!(matches!(err, Error::Invalid { .. }), "{err:?}");
    assert!(err.to_string().contains("0.162.0-alpha.17.2"), "{err}");

    // The same dump without a version: refused because its entries lack the
    // fields 0.140 requires.
    case.template.codex_version = None;
    let err = case.build().unwrap_err().to_string();
    assert!(err.contains("supports_reasoning_summaries"), "{err}");
    assert!(err.contains("base_instructions") || err.contains("supports_parallel_tool_calls"));

    // An older dump for a newer consumer, versions known: refused.
    let mut case = Case::new("0.162.0-alpha.17.2", CatalogSource::Bundled);
    case.template = bundled("0.140.0");
    assert!(case.build().is_err());
}

#[test]
fn bundled_source_reproduces_the_dump_and_is_deterministic() {
    let case = Case::new("0.162.0-alpha.17.2", CatalogSource::Bundled);
    let a = case.build().unwrap();
    let b = case.build().unwrap();
    assert_eq!(a, b);
    assert_eq!(a.sha8.len(), 8);
    assert_eq!(a.file_name(), format!("models-{}.json", a.sha8));
    assert_eq!(content_name(&a.bytes).unwrap().0, a.sha8);
    let dump: Value = serde_json::from_slice(&fixture("bundled-0.162.0-alpha.17.2.json")).unwrap();
    assert_eq!(Value::Array(models(&a)), dump["models"]);
    assert!(a.notes.is_empty(), "{:?}", a.notes);
}

#[test]
fn overrides_patch_window_max_compaction_name_and_visibility() {
    let mut case = Case::new("0.162.0-alpha.17.2", CatalogSource::Bundled);
    case.overrides.insert(
        "gpt-6-luna".into(),
        ModelOverride {
            context_window: Some(123_456),
            auto_compact: Some(100_000),
            display_name: Some("Luna (short)".into()),
            ..Default::default()
        },
    );
    case.overrides.insert(
        "gpt-5.5".into(),
        ModelOverride {
            context_window: Some(400_000),
            auto_compact: Some(390_000),
            hidden: true,
            ..Default::default()
        },
    );
    case.overrides.insert(
        "no-such-model".into(),
        ModelOverride {
            context_window: Some(64_000),
            ..Default::default()
        },
    );
    let f = case.build().unwrap();
    let luna = entry(&f, "gpt-6-luna");
    assert_eq!(luna["context_window"], 123_456);
    assert_eq!(luna["max_context_window"], 872_000);
    assert_eq!(luna["auto_compact_token_limit"], 100_000);
    assert_eq!(luna["display_name"], "Luna (short)");
    assert_eq!(luna["visibility"], "list");
    let g55 = entry(&f, "gpt-5.5");
    assert_eq!(g55["context_window"], 400_000);
    assert_eq!(g55["max_context_window"], 400_000, "max = max(max, window)");
    assert_eq!(g55["visibility"], "hide");
    let keys = note_keys(&f);
    assert!(
        keys.contains(&"models_note.max_raised".to_owned()),
        "{keys:?}"
    );
    assert!(
        keys.contains(&"models_note.compact_clamped".to_owned()),
        "{keys:?}"
    );
    assert!(keys.contains(&"models_note.override_unknown_model".to_owned()));
    assert!(!f.slugs.contains(&"no-such-model".to_owned()));
}

#[test]
fn invalid_override_values_refuse_the_build() {
    let mut case = Case::new("0.162.0-alpha.17.2", CatalogSource::Bundled);
    case.overrides.insert(
        "gpt-6-luna".into(),
        ModelOverride {
            context_window: Some(8_000),
            ..Default::default()
        },
    );
    assert!(case.build().is_err());
    case.overrides.insert(
        "gpt-6-luna".into(),
        ModelOverride {
            auto_compact: Some(0),
            ..Default::default()
        },
    );
    assert!(case.build().is_err());
}

#[test]
fn native_entries_are_kept_verbatim_including_unknown_fields() {
    let specs = native();
    let mut case = Case::new("0.162.0-alpha.17.2", CatalogSource::Native(specs.clone()));
    case.model = Some("gpt-6-astra".into());
    let f = case.build().unwrap();
    assert_eq!(
        f.slugs,
        specs.iter().map(|s| s.slug.clone()).collect::<Vec<_>>()
    );
    for s in &specs {
        assert_eq!(&entry(&f, &s.slug), s.raw.as_ref().unwrap());
    }
    let astra = entry(&f, "gpt-6-astra");
    assert_eq!(astra["prefer_websockets"], true);
    assert_eq!(tier_ids(&astra), ["priority", "ultrafast"]);
    assert!(f.notes.is_empty(), "{:?}", f.notes);
}

#[test]
fn native_entries_missing_a_required_field_get_it_from_the_consumer() {
    let mut specs = native();
    for s in &mut specs {
        if let Some(Value::Object(o)) = s.raw.as_mut() {
            o.shift_remove("truncation_policy");
        }
    }
    // 0.140 also requires base_instructions etc.: filled from its generic base.
    let case = Case::new("0.140.0", CatalogSource::Native(specs.clone()));
    let f = case.build().unwrap();
    for slug in &f.slugs {
        let e = entry(&f, slug);
        for field in required_fields(&v("0.140.0")) {
            assert!(e.get(field).is_some(), "{slug}: {field}");
        }
    }
    assert!(note_keys(&f).contains(&"models_note.filled_fields".to_owned()));
    // The verbatim part stays.
    assert_eq!(entry(&f, "gpt-6-astra")["prefer_websockets"], true);
}

#[test]
fn openai_list_uses_the_consumer_entry_then_feed_then_generic_and_only_line_tiers() {
    let feed_spec = ModelSpec {
        display_name: Some("Feed Model".into()),
        context_window: Some(500_000),
        max_context_window: Some(900_000),
        service_tiers: vec![ServiceTierSpec {
            id: "priority".into(),
            name: "Fast".into(),
            description: String::new(),
        }],
        ..ModelSpec::new("feed-model")
    };
    let mut case = Case::new(
        "0.162.0-alpha.17.2",
        CatalogSource::OpenAiList(vec![
            ModelSpec::new("gpt-6-luna"),
            ModelSpec::new("feed-model"),
            acme(),
        ]),
    );
    case.feed = vec![feed_spec];
    let f = case.build().unwrap();
    assert_eq!(f.slugs, ["gpt-6-luna", "feed-model", "acme-coder"]);
    let luna = entry(&f, "gpt-6-luna");
    // The consumer's own entry, but without tiers the line did not declare.
    assert_eq!(tier_ids(&luna), Vec::<String>::new());
    assert!(luna.get("default_service_tier").is_none());
    assert_eq!(luna["display_name"], "GPT-6-Luna");
    let feed = entry(&f, "feed-model");
    assert_eq!(feed["display_name"], "Feed Model");
    assert_eq!(feed["context_window"], 500_000);
    assert_eq!(feed["max_context_window"], 900_000);
    assert_eq!(tier_ids(&feed), Vec::<String>::new());
    let acme = entry(&f, "acme-coder");
    assert_eq!(acme["context_window"], 128_000);
    assert_eq!(acme["model_messages"]["instructions_template"], PROMPT);
    assert_eq!(acme["base_instructions"], PROMPT);
    assert_eq!(acme["default_reasoning_level"], "high");
    assert!(note_keys(&f).contains(&"models_note.generic_template".to_owned()));
}

/// User bug 103: turning the router off listed one "generic settings" note per
/// gpt-5.x name of the relay's `/v1/models`. Names are compared exactly with
/// the consumer's own dump, and the dump decides: the desktop app's Codex
/// (0.162.0-alpha.17.2; 0.163.0-alpha.10.2 bundles the same list) has no
/// entry for any of the older names. Earlier Codex versions had some of them,
/// and with such a consumer exactly those match.
#[test]
fn generic_notes_name_exactly_the_listed_models_the_consumer_does_not_bundle() {
    const RELAY: [&str; 12] = [
        "gpt-5",
        "gpt-5-codex",
        "gpt-5.1-codex-max",
        "gpt-5.2",
        "gpt-5.3-codex",
        "gpt-5.4",
        "gpt-5.4-mini",
        "gpt-5.5",
        "gpt-5.5-pro",
        "gpt-5.6",
        "gpt-5.6-sol",
        "gpt-6.1-sol",
    ];
    let generic = |version: &str| -> Vec<String> {
        let list = RELAY.iter().map(|m| ModelSpec::new(*m)).collect();
        let f = Case::new(version, CatalogSource::OpenAiList(list))
            .build()
            .unwrap();
        assert_eq!(
            f.slugs, RELAY,
            "{version}: every listed model is in the file"
        );
        let notes: Vec<String> = f
            .notes
            .iter()
            .filter(|n| n.text.key == "models_note.generic_template")
            .map(|n| n.text.args[0].1.clone())
            .collect();
        // Exactly the names the dump lacks.
        let dump = bundled(version);
        let missing: Vec<String> = RELAY
            .iter()
            .filter(|m| !dump.entries.iter().any(|e| e["slug"] == **m))
            .map(|m| (*m).to_owned())
            .collect();
        assert_eq!(notes, missing, "{version}");
        notes
    };
    assert_eq!(
        generic("0.162.0-alpha.17.2"),
        [
            "gpt-5",
            "gpt-5-codex",
            "gpt-5.1-codex-max",
            "gpt-5.2",
            "gpt-5.3-codex",
            "gpt-5.4",
            "gpt-5.4-mini",
            "gpt-5.5-pro",
            "gpt-5.6",
        ]
    );
    assert_eq!(
        generic("0.140.0"),
        [
            "gpt-5",
            "gpt-5-codex",
            "gpt-5.1-codex-max",
            "gpt-5.5-pro",
            "gpt-5.6",
            "gpt-5.6-sol",
            "gpt-6.1-sol",
        ]
    );
    generic("0.150.1");
}

#[test]
fn feed_source_keeps_bundled_entries_and_feed_tiers() {
    let feed = vec![
        ModelSpec::new("gpt-6-luna"),
        ModelSpec {
            service_tiers: vec![ServiceTierSpec {
                id: "priority".into(),
                name: "Fast".into(),
                description: String::new(),
            }],
            ..ModelSpec::new("gpt-7-next")
        },
    ];
    let case = Case::new("0.162.0-alpha.17.2", CatalogSource::Feed(feed));
    let f = case.build().unwrap();
    assert_eq!(
        entry(&f, "gpt-6-luna"),
        bundled("0.162.0-alpha.17.2").entries[3]
    );
    assert_eq!(tier_ids(&entry(&f, "gpt-7-next")), ["priority"]);
}

#[test]
fn generic_entries_match_the_golden_files_per_version() {
    for ver in ["0.140.0", "0.150.1", "0.162.0-alpha.17.2"] {
        let case = Case::new(ver, CatalogSource::OpenAiList(vec![acme()]));
        let f = case.build().unwrap();
        let got = serde_json::to_string_pretty(&entry(&f, "acme-coder")).unwrap() + "\n";
        let path = fixture_path(&format!("golden/generic-{ver}.json"));
        if std::env::var_os("SUPERBA_BLESS").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &got).unwrap();
        }
        let want = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(got, want, "{ver}: run with SUPERBA_BLESS=1 after reviewing");
    }
}

#[test]
fn old_consumers_get_legacy_instructions_only() {
    let case = Case::new("0.140.0", CatalogSource::OpenAiList(vec![acme()]));
    let f = case.build().unwrap();
    let e = entry(&f, "acme-coder");
    assert_eq!(e["base_instructions"], PROMPT);
    assert!(e.get("model_messages").is_none());
    assert_eq!(e["supports_reasoning_summaries"], false);
    assert_eq!(e["supports_parallel_tool_calls"], false);
}

#[test]
fn without_a_prompt_a_generic_entry_keeps_template_instructions_with_a_warning() {
    let mut case = Case::new(
        "0.162.0-alpha.17.2",
        CatalogSource::OpenAiList(vec![acme()]),
    );
    case.prompt = None;
    let f = case.build().unwrap();
    assert!(note_keys(&f).contains(&"models_note.generic_without_prompt".to_owned()));
    let e = entry(&f, "acme-coder");
    assert!(e["model_messages"]["instructions_template"].is_string());
}

#[test]
fn the_configured_model_is_always_listed() {
    let mut case = Case::new("0.162.0-alpha.17.2", CatalogSource::Native(native()));
    case.model = Some("gpt-5.5".into());
    let f = case.build().unwrap();
    assert!(
        f.slugs.contains(&"gpt-5.5".to_owned()),
        "taken from the template"
    );
    case.model = Some("my-local-model".into());
    let f = case.build().unwrap();
    assert_eq!(f.slugs.last().unwrap(), "my-local-model");
    assert!(note_keys(&f).contains(&"models_note.model_added".to_owned()));
}

#[test]
fn ultrafast_lists_the_tier_only_where_the_line_declares_it() {
    let mut case = Case::new("0.162.0-alpha.17.2", CatalogSource::Native(native()));
    case.speed = SpeedTier::Ultrafast;
    case.model = Some("gpt-6-luna".into());
    let f = case.build().unwrap();
    let with_ultra: Vec<String> = models(&f)
        .iter()
        .filter(|m| tier_ids(m).contains(&"ultrafast".to_owned()))
        .map(|m| m["slug"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(with_ultra, ["gpt-6-astra"]);
    assert!(!f.slugs.iter().any(|s| s.ends_with("-ultrafast")));
    assert!(note_keys(&f).contains(&"models_note.tier_not_offered_by_model".to_owned()));
}

#[test]
fn tier_suffix_lines_get_suffix_entries_without_tiers() {
    let mut case = Case::new("0.162.0-alpha.17.2", CatalogSource::Native(native()));
    case.suffix = true;
    case.speed = SpeedTier::Ultrafast;
    case.model = Some("gpt-6-astra-ultrafast".into());
    case.overrides.insert(
        "gpt-6-astra".into(),
        ModelOverride {
            context_window: Some(300_000),
            display_name: Some("Astra".into()),
            ..Default::default()
        },
    );
    let f = case.build().unwrap();
    let ultra: Vec<&String> = f
        .slugs
        .iter()
        .filter(|s| s.ends_with("-ultrafast"))
        .collect();
    assert_eq!(ultra, ["gpt-6-astra-ultrafast"]);
    let e = entry(&f, "gpt-6-astra-ultrafast");
    assert_eq!(tier_ids(&e), Vec::<String>::new());
    assert!(e.get("default_service_tier").is_none());
    assert_eq!(e["display_name"], "Astra Ultrafast");
    assert_eq!(
        e["context_window"], 300_000,
        "overrides follow the base model"
    );
    assert_eq!(entry(&f, "gpt-6-astra")["display_name"], "Astra");

    case.speed = SpeedTier::Fast;
    case.model = Some("gpt-6-luna-fast".into());
    let f = case.build().unwrap();
    let fast: Vec<&String> = f.slugs.iter().filter(|s| s.ends_with("-fast")).collect();
    assert_eq!(
        fast.len(),
        8,
        "every listed model offers priority: {fast:?}"
    );
    assert_eq!(
        entry(&f, "gpt-6-luna-fast")["display_name"],
        "GPT-6-Luna Fast"
    );
    assert!(!f.slugs.iter().any(|s| s.ends_with("-ultrafast")));
}

#[test]
fn a_stale_suffix_model_is_still_listed_and_standard_adds_no_suffix_entries() {
    let mut case = Case::new("0.162.0-alpha.17.2", CatalogSource::Native(native()));
    case.suffix = true;
    case.speed = SpeedTier::Standard;
    let f = case.build().unwrap();
    assert!(!f.slugs.iter().any(|s| s.ends_with("-fast")));
    case.model = Some("gpt-6-luna-ultrafast".into());
    let f = case.build().unwrap();
    assert!(f.slugs.contains(&"gpt-6-luna-ultrafast".to_owned()));
    assert!(note_keys(&f).contains(&"models_note.tier_not_offered_by_model".to_owned()));
}

#[test]
fn duplicate_slugs_keep_the_first_entry() {
    let case = Case::new(
        "0.162.0-alpha.17.2",
        CatalogSource::OpenAiList(vec![acme(), ModelSpec::new("acme-coder")]),
    );
    let f = case.build().unwrap();
    assert_eq!(f.slugs, ["acme-coder"]);
    assert!(note_keys(&f).contains(&"models_note.duplicate".to_owned()));
}

#[test]
fn an_empty_list_without_a_configured_model_is_refused() {
    let case = Case::new("0.162.0-alpha.17.2", CatalogSource::OpenAiList(Vec::new()));
    assert!(case.build().is_err());
}

#[test]
fn every_note_key_exists_in_the_core_catalog() {
    let mut case = Case::new("0.140.0", CatalogSource::OpenAiList(vec![acme()]));
    case.prompt = None;
    case.speed = SpeedTier::Ultrafast;
    case.model = Some("x".into());
    case.overrides.insert(
        "zzz".into(),
        ModelOverride {
            context_window: Some(20_000),
            ..Default::default()
        },
    );
    let f = case.build().unwrap();
    // en/zh-CN parity of the core locale files is checked by superba-core.
    let cat = superba_core::Catalog::new(superba_core::Locale::En);
    assert!(f.notes.len() >= 4, "{:?}", f.notes);
    for n in &f.notes {
        assert!(cat.get(&n.text.key).is_some(), "{}", n.text.key);
    }
}

#[test]
fn prices_are_found_whatever_the_case_and_for_dated_snapshots() {
    use superba_models::price::price_names;
    assert_eq!(price_names("GLM-5.3"), ["GLM-5.3", "glm-5.3"]);
    assert_eq!(
        price_names("deepseek-v4.1-flash-1017"),
        ["deepseek-v4.1-flash-1017", "deepseek-v4.1-flash"]
    );
    assert_eq!(
        price_names("gpt-x-2026-10-17"),
        ["gpt-x-2026-10-17", "gpt-x"]
    );
    assert_eq!(price_names("gpt-x-20261017"), ["gpt-x-20261017", "gpt-x"]);
    // Not a date: kept whole (a version, a size).
    assert_eq!(
        price_names("grok-4.20-0309-reasoning"),
        ["grok-4.20-0309-reasoning"]
    );
    assert_eq!(price_names("qwen3-coder-2507"), ["qwen3-coder-2507"]);
    assert_eq!(price_names("model-1999"), ["model-1999"]);
}

// ---------------------------------------------------------------------------
// Persistent mode's time budget (`model_messages.persistent_turn_budget`).

/// Superba's shipped model feed (`catalog/feeds/models.json`).
fn shipped_feed() -> Vec<ModelSpec> {
    let feed: Value =
        serde_json::from_str(include_str!("../../../catalog/feeds/models.json")).unwrap();
    serde_json::from_value(feed["models"].clone()).unwrap()
}

/// The budget of gpt-6.3-astra in openai/codex rust-v0.177.2 to 0.177.4
/// `models.json` (the instructions are checked against the 0.177.4 dump).
fn upstream_budget() -> Value {
    let dump: Value = serde_json::from_slice(&fixture("bundled-0.177.4.json")).unwrap();
    let astra = dump["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["slug"] == "gpt-6.3-astra")
        .unwrap();
    astra["model_messages"]["persistent_turn_budget"].clone()
}

fn budget(file: &CatalogFile, slug: &str) -> Value {
    entry(file, slug)["model_messages"]["persistent_turn_budget"].clone()
}

fn limit(hours: Option<u32>, renew: Option<bool>) -> PersistentLimit {
    PersistentLimit { hours, renew }
}

#[test]
fn the_shipped_feed_carries_the_upstream_budget_of_gpt_6_3_astra() {
    let feed = shipped_feed();
    let astra = feed.iter().find(|m| m.slug == "gpt-6.3-astra").unwrap();
    let b = astra.persistent_turn_budget.as_ref().unwrap();
    assert_eq!(b.to_codex_value(), upstream_budget());
    assert_eq!(b.budget_seconds, 86_400);
    assert_eq!(b.refresh_interval_seconds, Some(43_200));
    // Copied verbatim from the newest release the feed reads models from,
    // which moves with every catalog update.
    let source = b.source.as_deref().unwrap();
    assert!(
        source.starts_with("openai/codex rust-v")
            && source.ends_with(": codex-rs/models-manager/models.json"),
        "{source}"
    );
    // No other model has one upstream.
    let with: Vec<&str> = feed
        .iter()
        .filter(|m| m.persistent_turn_budget.is_some())
        .map(|m| m.slug.as_str())
        .collect();
    assert_eq!(with, ["gpt-6.3-astra"]);
}

#[test]
fn a_generic_entry_gets_the_feed_budget_on_codex_without_the_model() {
    // Codex 0.177.1 reads the field but does not bundle gpt-6.3-astra: its
    // generic entry used to have no budget.
    let mut case = Case::new(
        "0.177.1",
        CatalogSource::OpenAiList(vec![ModelSpec::new("gpt-6.3-astra"), acme()]),
    );
    case.feed = shipped_feed();
    let f = case.build().unwrap();
    assert!(note_keys(&f).contains(&"models_note.generic_template".to_owned()));
    let e = entry(&f, "gpt-6.3-astra");
    assert_eq!(e["model_messages"]["instructions_template"], PROMPT);
    assert_eq!(budget(&f, "gpt-6.3-astra"), upstream_budget());
    assert!(budget(&f, "acme-coder").is_null());
    assert_eq!(f.persistent_budgets, ["gpt-6.3-astra"]);
    // Nothing of Superba's own (the provenance) reaches Codex.
    assert!(!String::from_utf8_lossy(&f.bytes).contains("openai/codex rust-v"));
    // The default limit changes nothing and says nothing.
    assert!(!note_keys(&f).contains(&"models_note.persistent_limit".to_owned()));
}

#[test]
fn a_bundled_entry_keeps_the_budget_codex_ships() {
    let mut case = Case::new("0.177.4", CatalogSource::Bundled);
    case.feed = shipped_feed();
    let f = case.build().unwrap();
    assert_eq!(budget(&f, "gpt-6.3-astra"), upstream_budget());
    assert_eq!(f.persistent_budgets, ["gpt-6.3-astra"]);
    // Bundled entries are Codex's own bytes: the default limit leaves them be.
    let dump: Value = serde_json::from_slice(&fixture("bundled-0.177.4.json")).unwrap();
    assert_eq!(
        entry(&f, "gpt-6.3-astra")["model_messages"],
        dump["models"][0]["model_messages"]
    );
}

#[test]
fn generic_entries_do_not_inherit_the_template_models_budget() {
    // 0.177.4 lists gpt-6.3-astra first: it is the template of generic entries.
    let mut case = Case::new("0.177.4", CatalogSource::OpenAiList(vec![acme()]));
    case.feed = shipped_feed();
    let f = case.build().unwrap();
    assert!(budget(&f, "acme-coder").is_null());
    assert!(f.persistent_budgets.is_empty());
    // Without a prompt the template's instructions stay, its budget does not.
    case.prompt = None;
    let f = case.build().unwrap();
    let messages = &entry(&f, "acme-coder")["model_messages"];
    assert!(messages.get("instructions_template").is_some());
    assert!(messages.get("persistent_turn_budget").is_none());
}

#[test]
fn the_hours_limit_sets_the_budget_and_rewrites_the_hours_in_the_instructions() {
    for (version, source) in [
        ("0.177.4", CatalogSource::Bundled),
        (
            "0.177.1",
            CatalogSource::OpenAiList(vec![ModelSpec::new("gpt-6.3-astra")]),
        ),
    ] {
        let mut case = Case::new(version, source);
        case.feed = shipped_feed();
        case.persistent = limit(Some(48), None);
        let f = case.build().unwrap();
        let b = budget(&f, "gpt-6.3-astra");
        assert_eq!(b["budget_seconds"], 172_800, "{version}");
        // Renewal stays on: half the budget, as upstream.
        assert_eq!(b["refresh_interval_seconds"], 86_400, "{version}");
        let instructions = b["instructions"].as_str().unwrap();
        assert!(
            instructions.contains("Use your 48-hour time budget fully"),
            "{version}: {instructions}"
        );
        assert!(!instructions.contains("24-hour"), "{version}");
        // Everything else is upstream's.
        let up = upstream_budget();
        assert_eq!(b["deadline_template"], up["deadline_template"], "{version}");
        assert_eq!(
            instructions.replace("48-hour", "24-hour"),
            up["instructions"].as_str().unwrap(),
            "{version}"
        );
        assert!(
            note_keys(&f).contains(&"models_note.persistent_limit".to_owned()),
            "{version}"
        );
    }
}

#[test]
fn renewal_off_drops_the_refresh_interval_and_on_keeps_half_the_budget() {
    let build = |l: PersistentLimit| {
        let mut case = Case::new("0.177.4", CatalogSource::Bundled);
        case.persistent = l;
        budget(&case.build().unwrap(), "gpt-6.3-astra")
    };
    let off = build(limit(None, Some(false)));
    assert_eq!(off["budget_seconds"], 86_400);
    assert!(off.get("refresh_interval_seconds").is_none(), "{off}");
    assert_eq!(off["instructions"], upstream_budget()["instructions"]);

    let off = build(limit(Some(6), Some(false)));
    assert_eq!(off["budget_seconds"], 21_600);
    assert!(off.get("refresh_interval_seconds").is_none());
    assert!(
        off["instructions"]
            .as_str()
            .unwrap()
            .contains("Use your 6-hour time budget")
    );

    let on = build(limit(Some(1), Some(true)));
    assert_eq!(on["budget_seconds"], 3_600);
    assert_eq!(on["refresh_interval_seconds"], 1_800);

    let max = build(limit(Some(720), None));
    assert_eq!(max["budget_seconds"], 2_592_000);
    assert_eq!(max["refresh_interval_seconds"], 1_296_000);
}

#[test]
fn tier_suffix_copies_carry_the_limited_budget() {
    // A provider list that offers Fast for gpt-6.3-astra.
    let listed = ModelSpec {
        service_tiers: vec![ServiceTierSpec {
            id: "priority".into(),
            name: "Fast".into(),
            description: String::new(),
        }],
        ..ModelSpec::new("gpt-6.3-astra")
    };
    for (version, source) in [
        ("0.177.4", CatalogSource::Bundled),
        ("0.177.1", CatalogSource::OpenAiList(vec![listed.clone()])),
    ] {
        let mut case = Case::new(version, source);
        case.feed = shipped_feed();
        case.suffix = true;
        case.speed = SpeedTier::Fast;
        case.persistent = limit(Some(12), Some(false));
        let f = case.build().unwrap();
        let base = budget(&f, "gpt-6.3-astra");
        assert_eq!(base["budget_seconds"], 43_200, "{version}");
        let copy = budget(&f, "gpt-6.3-astra-fast");
        assert_eq!(copy, base, "{version}");
        assert!(
            f.persistent_budgets
                .contains(&"gpt-6.3-astra-fast".to_owned()),
            "{version}: {:?}",
            f.persistent_budgets
        );
    }
}

#[test]
fn codex_before_0_177_gets_no_budget_and_the_limit_says_it_has_no_effect() {
    let mut case = Case::new(
        "0.162.0-alpha.17.2",
        CatalogSource::OpenAiList(vec![ModelSpec::new("gpt-6.3-astra")]),
    );
    case.feed = shipped_feed();
    let f = case.build().unwrap();
    assert!(budget(&f, "gpt-6.3-astra").is_null());
    assert!(f.persistent_budgets.is_empty());
    assert!(!note_keys(&f).contains(&"models_note.persistent_not_read".to_owned()));

    case.persistent = limit(Some(48), Some(false));
    let f = case.build().unwrap();
    assert!(budget(&f, "gpt-6.3-astra").is_null());
    assert!(!String::from_utf8_lossy(&f.bytes).contains("persistent_turn_budget"));
    assert!(note_keys(&f).contains(&"models_note.persistent_not_read".to_owned()));
}

#[test]
fn a_provider_entry_without_a_budget_gets_the_one_codex_bundles() {
    // A relay's Codex-native entry from an older models.json, on a Codex that
    // bundles gpt-6.3-astra: Codex's own budget, not the feed's copy.
    let dump: Value = serde_json::from_slice(&fixture("bundled-0.177.4.json")).unwrap();
    let mut relay = dump["models"][0].clone();
    relay.as_object_mut().unwrap().remove("model_messages");
    let mut case = Case::new(
        "0.177.4",
        CatalogSource::Native(vec![ModelSpec::from_codex_entry(&relay).unwrap()]),
    );
    let mut feed = shipped_feed();
    let astra = feed.iter_mut().find(|m| m.slug == "gpt-6.3-astra").unwrap();
    astra
        .persistent_turn_budget
        .as_mut()
        .unwrap()
        .budget_seconds = 1;
    case.feed = feed;
    let f = case.build().unwrap();
    assert_eq!(budget(&f, "gpt-6.3-astra"), upstream_budget());
}

#[test]
fn a_model_codex_bundles_without_a_budget_gets_none_from_the_feed() {
    // Codex decides for the models it knows.
    let mut case = Case::new("0.177.4", CatalogSource::Bundled);
    let mut feed = shipped_feed();
    let astra = feed
        .iter()
        .find(|m| m.slug == "gpt-6.3-astra")
        .unwrap()
        .clone();
    let sol = feed.iter_mut().find(|m| m.slug == "gpt-6.2-sol").unwrap();
    sol.persistent_turn_budget = astra.persistent_turn_budget;
    case.feed = feed;
    let f = case.build().unwrap();
    assert!(budget(&f, "gpt-6.2-sol").is_null());
    assert_eq!(f.persistent_budgets, ["gpt-6.3-astra"]);
}

#[test]
fn router_aliases_get_their_models_budget() {
    let mut case = Case::new(
        "0.177.1",
        CatalogSource::OpenAiList(vec![ModelSpec::new("krill/gpt-6.3-astra")]),
    );
    case.feed = shipped_feed();
    case.persistent = limit(Some(2), None);
    let f = case.build().unwrap();
    let b = budget(&f, "krill/gpt-6.3-astra");
    assert_eq!(b["budget_seconds"], 7_200);
    assert_eq!(b["refresh_interval_seconds"], 3_600);
}
