//! `spb prompt show|set|clear|backups|restore` against the real switching
//! service in a temporary home: developer instructions stored in a profile
//! (like `spb settings set`), the global AGENTS.md written after a backup,
//! cleared, listed and restored; text from `--file` or stdin; blank text
//! refused; `--json`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use clap::Parser;
use superba_cli::{Cli, Output, Runtime};
use superba_core::{
    AuthMode, DataDir, EnvSource, LocalContext, MapEnv, Profile, ProfileId, ProfileSet, SiteId,
    catalog,
};
use superba_switch::{Switcher, SwitcherDeps};

const TEXT: &str =
    "Answer in 中文.\nQuote \"exact\" names; keep C:\\paths and \"\"\" as they are.\n";

struct World {
    tmp: tempfile::TempDir,
    stdin: Arc<Mutex<String>>,
}

impl World {
    fn new() -> Self {
        let w = Self {
            tmp: tempfile::tempdir().unwrap(),
            stdin: Arc::default(),
        };
        std::fs::create_dir_all(w.codex()).unwrap();
        std::fs::create_dir_all(w.data()).unwrap();
        std::fs::write(w.codex().join("config.toml"), "model = \"gpt-5.5\"\n").unwrap();
        let mut set = ProfileSet::default();
        set.profiles.push(Profile {
            id: ProfileId::new("relay"),
            name: "Relay".into(),
            builtin: None,
            site_id: SiteId::new(catalog::KRILL_SITE_ID),
            line_id: None,
            backup_lines: Vec::new(),
            disabled_lines: Default::default(),
            auth_mode: AuthMode::ApiKey,
            key_ref: None,
            base_url_override: None,
            model: Default::default(),
            codex_settings: Default::default(),
            model_overrides: Default::default(),
            model_picker: Default::default(),
            compaction: Default::default(),
            anthropic: None,
            model_source: None,
            persistent_limit: Default::default(),
            video_tools: false,
            websocket_off: false,
        });
        std::fs::write(
            w.data().join("profiles.json"),
            serde_json::to_string_pretty(&set).unwrap(),
        )
        .unwrap();
        w
    }

    fn codex(&self) -> PathBuf {
        self.tmp.path().join("home/.codex")
    }

    fn data(&self) -> PathBuf {
        self.tmp.path().join("data")
    }

    fn agents(&self) -> Option<String> {
        std::fs::read_to_string(self.codex().join("AGENTS.md")).ok()
    }

    fn input(&self, path: &str, text: &str) -> String {
        let p = self.tmp.path().join(path);
        std::fs::write(&p, text).unwrap();
        p.to_string_lossy().into_owned()
    }

    fn runtime(&self) -> Runtime {
        let env: Arc<dyn EnvSource> = Arc::new(
            MapEnv::new()
                .with("SUPERBA_SECRET_BACKEND", "file")
                .with("SUPERBA_LOCALE", "en"),
        );
        let ctx = LocalContext::new(
            self.tmp.path().join("home"),
            DataDir::new(self.data()),
            env.clone(),
        );
        let service = Arc::new(Switcher::new(SwitcherDeps::with_defaults(ctx)));
        let mut rt = Runtime::with_service(service);
        rt.env = env;
        rt.interactive = false;
        let stdin = self.stdin.clone();
        rt.read_stdin_all = Arc::new(move || Ok(std::mem::take(&mut *stdin.lock().unwrap())));
        rt
    }

    async fn spb(&self, args: &[&str]) -> (u8, String, String) {
        let cli = Cli::try_parse_from(std::iter::once("spb").chain(args.iter().copied())).unwrap();
        let (mut out, stdout, stderr) = Output::capture();
        let code = superba_cli::run(&cli, &self.runtime(), &mut out).await;
        (code, stdout.contents(), stderr.contents())
    }
}

fn json(stdout: &str) -> serde_json::Value {
    serde_json::from_str(stdout).unwrap_or_else(|e| panic!("{e}: {stdout}"))
}

#[tokio::test]
async fn developer_instructions_are_stored_in_the_profile() {
    let w = World::new();
    let file = w.input("dev.txt", TEXT);
    let (code, stdout, stderr) = w
        .spb(&[
            "prompt",
            "set",
            "developer",
            "--file",
            &file,
            "--profile",
            "relay",
        ])
        .await;
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("relay"), "{stdout}");
    assert!(
        stdout.contains("switch"),
        "applies at the next switch: {stdout}"
    );
    // Not written into config.toml until the profile is applied.
    let config = std::fs::read_to_string(w.codex().join("config.toml")).unwrap();
    assert!(!config.contains("developer_instructions"), "{config}");

    let (code, stdout, _) = w
        .spb(&["prompt", "show", "developer", "--profile", "relay"])
        .await;
    assert_eq!(code, 0);
    for expected in [
        "Developer instructions (developer_instructions)",
        "Relay (relay), not applied",
        &format!("In the profile: {} bytes", TEXT.len()),
        "In config.toml: (not set)",
        "Codex adds these instructions as a developer message",
        "Answer in 中文.",
        "keep C:\\paths and \"\"\" as they are.",
    ] {
        assert!(stdout.contains(expected), "{expected:?} in\n{stdout}");
    }
    let (_, stdout, _) = w
        .spb(&[
            "--json",
            "prompt",
            "show",
            "developer",
            "--profile",
            "relay",
        ])
        .await;
    let v = json(&stdout);
    assert_eq!(v["managed"], TEXT, "{v}");
    assert_eq!(v["applied"], false);

    // Clear stores it as removed.
    let (code, stdout, stderr) = w
        .spb(&["prompt", "clear", "dev", "--profile", "relay"])
        .await;
    assert_eq!(code, 0, "{stdout}{stderr}");
    let (_, stdout, _) = w
        .spb(&["prompt", "show", "developer", "--profile", "relay"])
        .await;
    assert!(stdout.contains("In the profile: (removed)"), "{stdout}");

    // Without --profile it goes to the applied profile, and none is applied.
    *w.stdin.lock().unwrap() = "text".into();
    let (code, stdout, stderr) = w.spb(&["prompt", "set", "developer"]).await;
    assert_eq!(code, 2, "{stdout}{stderr}");
}

#[tokio::test]
async fn agents_md_is_written_backed_up_cleared_and_restored() {
    let w = World::new();
    let (code, stdout, _) = w.spb(&["prompt", "show", "agents"]).await;
    assert_eq!(code, 0);
    assert!(stdout.contains("There is no AGENTS.md yet."), "{stdout}");

    // From stdin.
    *w.stdin.lock().unwrap() = TEXT.into();
    let (code, stdout, stderr) = w.spb(&["prompt", "set", "agents"]).await;
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(w.agents().as_deref(), Some(TEXT));
    assert!(stdout.contains("There was no previous file"), "{stdout}");
    assert!(stdout.contains("before each request"), "{stdout}");

    // From a file: the old text is backed up first.
    let file = w.input("agents.txt", "Second version\n");
    let (code, stdout, stderr) = w
        .spb(&["prompts", "set", "agents.md", "--file", &file])
        .await;
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(w.agents().as_deref(), Some("Second version\n"));
    assert!(stdout.contains("spb prompt restore"), "{stdout}");

    // Clear deletes it, after another backup.
    let (code, stdout, stderr) = w.spb(&["--json", "prompt", "clear", "agents"]).await;
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(w.agents(), None);
    let cleared = json(&stdout);
    assert!(cleared["sha256"].is_null(), "{cleared}");
    let last = cleared["backup"]["id"].as_str().unwrap().to_owned();
    let (code, stdout, _) = w.spb(&["prompt", "clear", "agents"]).await;
    assert_eq!(code, 0);
    assert!(stdout.contains("nothing to clear"), "{stdout}");

    // Both backups listed; the restore brings the cleared text back.
    let (code, stdout, _) = w.spb(&["--json", "prompt", "backups"]).await;
    assert_eq!(code, 0);
    let list = json(&stdout);
    assert_eq!(list.as_array().unwrap().len(), 2, "{list}");
    let (code, stdout, _) = w.spb(&["prompt", "backups"]).await;
    assert_eq!(code, 0);
    assert!(stdout.contains(&last), "{stdout}");
    let (code, stdout, stderr) = w.spb(&["prompt", "restore", &last]).await;
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(w.agents().as_deref(), Some("Second version\n"));
    let (_, stdout, _) = w.spb(&["prompt", "restore", &last]).await;
    assert!(stdout.contains("same as this backup"), "{stdout}");

    let (code, stdout, _) = w.spb(&["prompt", "show"]).await;
    assert_eq!(code, 0);
    for expected in [
        "Global AGENTS.md",
        "Size: 14 of 32768 bytes (project_doc_max_bytes)",
        "2 backups (spb prompt backups).",
        "Second version",
    ] {
        assert!(stdout.contains(expected), "{expected:?} in\n{stdout}");
    }
}

#[tokio::test]
async fn blank_text_and_profiles_for_agents_md_are_refused() {
    let w = World::new();
    std::fs::write(w.codex().join("AGENTS.md"), "keep\n").unwrap();
    *w.stdin.lock().unwrap() = "  \n".into();
    let (code, stdout, stderr) = w.spb(&["prompt", "set", "agents"]).await;
    assert_eq!(code, 2, "{stdout}{stderr}");
    assert!(
        format!("{stdout}{stderr}").contains("Clear it instead"),
        "{stdout}{stderr}"
    );
    let file = w.input("x.txt", "text\n");
    let (code, _, stderr) = w
        .spb(&[
            "prompt",
            "set",
            "agents",
            "--file",
            &file,
            "--profile",
            "relay",
        ])
        .await;
    assert_eq!(code, 2);
    assert!(stderr.contains("leave out --profile"), "{stderr}");
    assert_eq!(w.agents().as_deref(), Some("keep\n"));

    // An override with text is named.
    std::fs::write(w.codex().join("AGENTS.override.md"), "wins\n").unwrap();
    let (_, stdout, _) = w.spb(&["prompt", "show", "agents"]).await;
    assert!(
        stdout.contains("AGENTS.override.md exists and has text"),
        "{stdout}"
    );
}
