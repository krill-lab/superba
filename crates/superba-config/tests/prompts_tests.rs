//! The prompts Superba edits, in an isolated temporary home:
//!
//! - `developer_instructions` through the settings engine (a profile's owned
//!   key): multi-line text with quotes, backslashes, CJK and `"""` round-trips
//!   through TOML; the user's other keys and comments stay byte for byte; a
//!   profile that manages it as removed deletes the key; one that stops
//!   managing it gives the user's original value back; the switch keeps a
//!   pre-image backup.
//! - The global `AGENTS.md` (`superba_config::prompts`): write, backup and
//!   read back, clear (delete with a backup), the change check, CRLF and the
//!   byte order mark, `AGENTS.override.md` (active only with text), the size
//!   limits, the budget from `config.toml`, and symbolic links never written
//!   through.

mod common;

use common::*;
use pretty_assertions::assert_eq;
use superba_config::codex_files::EditorStore;
use superba_config::prompts::{AgentsMdWrite, budget, new_bytes, read_agents_md, write_agents_md};
use superba_core::prompts::{DEFAULT_PROJECT_DOC_MAX_BYTES, PROMPT_MAX_BYTES};
use superba_core::{BackupSource, ConfigEngine, Error, SettingValue, Timestamp};

/// Everything TOML has to escape, over several paragraphs.
const TRICKY: &str = "你是这个仓库里细心的助手。\n\n\
    Quote \"exact\" names and 'single' ones; a \\ backslash and C:\\path\\to stay.\n\
    A triple quote \"\"\" inside, and ''' too.\n\
    \tTabs, trailing spaces   \n\
    Emoji 🦐 and a final \"quote\"";

const USER_CONFIG: &str = "# my own settings (comments stay)\n\
    model = \"gpt-5.5\"\n\
    developer_instructions = \"\"\"\n\
    My own instructions,\n\
    from before Superba.\"\"\"\n\
    \n\
    [mcp_servers.docs]\n\
    command = \"npx\" # keep me\n\
    args = [\"-y\", \"docs\"]\n";

fn value(config: &str, path: &str) -> Option<toml::Value> {
    let parsed: toml::Value = toml::from_str(config).unwrap();
    path.split('.')
        .try_fold(&parsed, |node, part| node.get(part))
        .cloned()
}

fn without_owned(config: &str) -> String {
    config
        .lines()
        .filter(|l| {
            !l.starts_with("model_provider")
                && !l.starts_with("openai_base_url")
                && !l.starts_with("developer_instructions")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ------------------------------------------------------- developer_instructions

#[tokio::test]
async fn developer_instructions_round_trip_and_keep_the_users_other_keys() {
    let env = Env::new();
    env.write_config(USER_CONFIG);
    let mut desired = apikey(OVERSEAS);
    desired
        .settings
        .set("developer_instructions", TRICKY)
        .unwrap();
    let plan = env.engine.plan(&env.home, &desired).await.unwrap();
    env.engine.apply(&plan).await.unwrap();
    let written = env.config();
    assert_eq!(
        value(&written, "developer_instructions"),
        Some(toml::Value::String(TRICKY.into())),
        "the text must come back exactly:\n{written}"
    );
    // Everything else the user wrote is still there, comments included.
    for line in [
        "# my own settings (comments stay)",
        "model = \"gpt-5.5\"",
        "[mcp_servers.docs]",
        "command = \"npx\" # keep me",
        "args = [\"-y\", \"docs\"]",
    ] {
        assert!(written.contains(line), "{line:?} lost:\n{written}");
    }
    // The settings engine reads it back as the same value.
    let values = superba_config::settings::read_config_values(Some(written.as_bytes())).unwrap();
    assert_eq!(
        values.get("developer_instructions"),
        Some(&SettingValue::String(TRICKY.into()))
    );

    // Removed (Clear): the key goes, nothing else changes.
    desired.settings.unset("developer_instructions").unwrap();
    let plan = env.engine.plan(&env.home, &desired).await.unwrap();
    env.engine.apply(&plan).await.unwrap();
    let cleared = env.config();
    assert_eq!(value(&cleared, "developer_instructions"), None, "{cleared}");
    assert!(!cleared.contains("developer_instructions"), "{cleared}");
    assert_eq!(without_owned(&cleared), without_owned(&written));

    // Not managed any more: the user's own text from before Superba is back.
    desired.settings.forget("developer_instructions");
    let plan = env.engine.plan(&env.home, &desired).await.unwrap();
    env.engine.apply(&plan).await.unwrap();
    let released = env.config();
    assert_eq!(
        value(&released, "developer_instructions"),
        value(USER_CONFIG, "developer_instructions"),
        "{released}"
    );
}

#[tokio::test]
async fn developer_instructions_switch_keeps_a_pre_image_backup() {
    let env = Env::new();
    env.write_config(USER_CONFIG);
    let mut desired = apikey(OVERSEAS);
    desired
        .settings
        .set("developer_instructions", "First version")
        .unwrap();
    let plan = env.engine.plan(&env.home, &desired).await.unwrap();
    env.engine.apply(&plan).await.unwrap();
    desired
        .settings
        .set("developer_instructions", TRICKY)
        .unwrap();
    let plan = env.engine.plan(&env.home, &desired).await.unwrap();
    let change = plan
        .key_changes
        .iter()
        .find(|c| c.path == "developer_instructions")
        .expect("the preview names the key");
    assert_eq!(change.before.as_deref(), Some("\"First version\""));
    env.engine.apply(&plan).await.unwrap();

    // The editor's backup list shows the pre-image of each switch, and the
    // one before the second switch holds the first version.
    let store = EditorStore::new(env.ctx.clone());
    let backups = store
        .list(&Default::default(), env.home.root(), "This computer")
        .unwrap();
    let pre = backups
        .iter()
        .filter(|b| b.id.starts_with("switch-g") && b.id.ends_with("-config"))
        .map(|b| {
            let c = store.read(&b.id, env.home.root(), "This computer").unwrap();
            String::from_utf8(c.contents.expose().to_vec()).unwrap()
        })
        .collect::<Vec<_>>();
    assert!(
        pre.iter().any(|c| value(c, "developer_instructions")
            == Some(toml::Value::String("First version".into()))),
        "{pre:?}"
    );
    assert!(
        pre.iter().any(|c| c == USER_CONFIG),
        "the first switch's pre-image is the user's file: {pre:?}"
    );
}

// ------------------------------------------------------------------ AGENTS.md

fn store(env: &Env) -> EditorStore {
    EditorStore::new(env.ctx.clone())
}

fn write<'a>(text: Option<&'a str>, expected: Option<&'a str>) -> AgentsMdWrite<'a> {
    AgentsMdWrite {
        text,
        expected,
        source: BackupSource::BeforeEdit,
        at: Timestamp::from_millis(1_790_000_000_000),
    }
}

fn agents(env: &Env) -> Option<String> {
    std::fs::read_to_string(env.home.agents_md()).ok()
}

#[test]
fn agents_md_write_backup_and_clear() {
    let env = Env::new();
    let read = read_agents_md(&env.home, None);
    assert_eq!(read.path, env.home.agents_md());
    assert_eq!((read.text.clone(), read.sha256.clone()), (None, None));
    assert_eq!(read.read_only, None);
    assert_eq!(read.budget, DEFAULT_PROJECT_DOC_MAX_BYTES);

    // A new file: no backup to take.
    let first = write_agents_md(&env.home, &store(&env), write(Some(TRICKY), None)).unwrap();
    assert_eq!(agents(&env).as_deref(), Some(TRICKY));
    assert!(first.backup.is_none());
    assert!(!first.unchanged);
    let read = read_agents_md(&env.home, None);
    assert_eq!(read.text.as_deref(), Some(TRICKY));
    assert_eq!(read.sha256, first.sha256);

    // Replacing it seals the old text first.
    let second = write_agents_md(
        &env.home,
        &store(&env),
        write(Some("Second version\n"), read.sha256.as_deref()),
    )
    .unwrap();
    assert_eq!(agents(&env).as_deref(), Some("Second version\n"));
    let backup = second.backup.expect("a backup of the first text");
    assert_eq!(backup.size, TRICKY.len() as u64);
    let (listed, contents) = store(&env).agents_backup_read(&backup.id).unwrap();
    assert_eq!(listed, backup);
    assert_eq!(contents.expose(), TRICKY.as_bytes());
    // Backups are not readable on disk.
    let sealed = std::fs::read_dir(env.ctx.data_dir.editor_backups_dir().join("agents"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(
        !std::fs::read(&sealed)
            .unwrap()
            .windows(8)
            .any(|w| w == b"\xe4\xbd\xa0\xe6\x98\xaf\xe8\xbf"),
        "the backup is encrypted"
    );

    // The same text again changes nothing and takes no backup.
    let same = write_agents_md(
        &env.home,
        &store(&env),
        write(Some("Second version\n"), second.sha256.as_deref()),
    )
    .unwrap();
    assert!(same.unchanged && same.backup.is_none());

    // Clear deletes the file, after a backup of its text.
    let later = AgentsMdWrite {
        at: Timestamp::from_millis(1_790_000_060_000),
        ..write(None, second.sha256.as_deref())
    };
    let cleared = write_agents_md(&env.home, &store(&env), later).unwrap();
    assert_eq!(agents(&env), None);
    assert_eq!(cleared.sha256, None);
    let backup = cleared.backup.expect("a backup before deleting");
    let (_, contents) = store(&env).agents_backup_read(&backup.id).unwrap();
    assert_eq!(contents.expose(), b"Second version\n");
    // Newest first, two backups of this file.
    let listed = store(&env).agents_backups(&env.home.agents_md()).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, backup.id);
    assert!(
        store(&env)
            .agents_backups(&env.tmp.path().join("other/AGENTS.md"))
            .unwrap()
            .is_empty()
    );
    // Clearing an absent file is nothing to do.
    let again = write_agents_md(&env.home, &store(&env), write(None, None)).unwrap();
    assert!(again.unchanged && again.backup.is_none());
}

#[test]
fn agents_md_refuses_a_file_changed_since_it_was_read() {
    let env = Env::new();
    std::fs::write(env.home.agents_md(), "mine\n").unwrap();
    let read = read_agents_md(&env.home, None);
    std::fs::write(env.home.agents_md(), "changed by hand\n").unwrap();
    for text in [Some("from Superba\n"), None] {
        let err = write_agents_md(&env.home, &store(&env), write(text, read.sha256.as_deref()))
            .unwrap_err();
        assert!(matches!(err, Error::Conflict { .. }), "{err:?}");
        assert_eq!(agents(&env).as_deref(), Some("changed by hand\n"));
    }
    // A file created since it was read as absent is not replaced either.
    let err = write_agents_md(&env.home, &store(&env), write(Some("x"), None)).unwrap_err();
    assert!(matches!(err, Error::Conflict { .. }), "{err:?}");
    assert!(
        store(&env)
            .agents_backups(&env.home.agents_md())
            .unwrap()
            .is_empty(),
        "no backup for a refused write"
    );
}

#[test]
fn agents_md_refuses_blank_and_oversized_text() {
    let env = Env::new();
    std::fs::write(env.home.agents_md(), "keep\n").unwrap();
    let sha = read_agents_md(&env.home, None).sha256;
    for text in [" \n\t ".to_owned(), "x".repeat(PROMPT_MAX_BYTES + 1)] {
        let err = write_agents_md(&env.home, &store(&env), write(Some(&text), sha.as_deref()))
            .unwrap_err();
        assert!(matches!(err, Error::Invalid { .. }), "{err:?}");
    }
    assert_eq!(agents(&env).as_deref(), Some("keep\n"));
    // The limit itself is fine.
    let max = "y".repeat(PROMPT_MAX_BYTES);
    write_agents_md(&env.home, &store(&env), write(Some(&max), sha.as_deref())).unwrap();
    assert_eq!(agents(&env).map(|t| t.len()), Some(PROMPT_MAX_BYTES));
    // A file larger than Superba edits is shown read-only.
    std::fs::write(env.home.agents_md(), "z".repeat(PROMPT_MAX_BYTES + 10)).unwrap();
    let read = read_agents_md(&env.home, None);
    assert!(read.read_only.is_some());
    assert_eq!(read.size, PROMPT_MAX_BYTES as u64 + 10);
}

#[test]
fn agents_md_keeps_crlf_and_drops_the_byte_order_mark() {
    let env = Env::new();
    std::fs::write(env.home.agents_md(), "\u{feff}one\r\ntwo\r\n").unwrap();
    let read = read_agents_md(&env.home, None);
    assert_eq!(read.text.as_deref(), Some("one\ntwo\n"));
    assert!(read.crlf);
    write_agents_md(
        &env.home,
        &store(&env),
        write(Some("one\ntwo\nthree\n"), read.sha256.as_deref()),
    )
    .unwrap();
    assert_eq!(agents(&env).as_deref(), Some("one\r\ntwo\r\nthree\r\n"));
    // LF files stay LF; CRLF typed into an LF file becomes LF.
    assert_eq!(new_bytes("a\r\nb\n", Some(b"x\ny\n")), b"a\nb\n");
    assert_eq!(new_bytes("a\nb", None), b"a\nb");
}

#[test]
fn agents_md_not_utf8_is_read_only() {
    let env = Env::new();
    std::fs::write(env.home.agents_md(), b"\xff\xfe bad").unwrap();
    let read = read_agents_md(&env.home, None);
    assert!(read.text.is_none());
    assert!(read.sha256.is_some());
    assert!(read.read_only.is_some());
}

#[test]
fn agents_override_is_active_only_with_text() {
    let env = Env::new();
    std::fs::write(env.home.agents_md(), "global\n").unwrap();
    assert_eq!(read_agents_md(&env.home, None).override_file, None);

    std::fs::write(env.home.agents_override_md(), " \n\n").unwrap();
    let blank = read_agents_md(&env.home, None).override_file.unwrap();
    assert_eq!(blank.path, env.home.agents_override_md());
    assert!(!blank.active, "Codex skips a blank override");

    std::fs::write(env.home.agents_override_md(), "override wins\n").unwrap();
    let active = read_agents_md(&env.home, None).override_file.unwrap();
    assert!(active.active);
    assert_eq!(active.size, 14);
    // AGENTS.md itself stays editable.
    assert_eq!(read_agents_md(&env.home, None).read_only, None);

    // A directory of that name is not a file: Codex skips it.
    std::fs::remove_file(env.home.agents_override_md()).unwrap();
    std::fs::create_dir(env.home.agents_override_md()).unwrap();
    assert_eq!(read_agents_md(&env.home, None).override_file, None);
}

#[test]
fn budget_comes_from_config_toml() {
    assert_eq!(budget(None), (DEFAULT_PROJECT_DOC_MAX_BYTES, false));
    assert_eq!(
        budget(Some(b"project_doc_max_bytes = 65536\n")),
        (65536, true)
    );
    assert_eq!(budget(Some(b"project_doc_max_bytes = 0\n")), (0, true));
    assert_eq!(
        budget(Some(b"project_doc_max_bytes = \"big\"\n")),
        (DEFAULT_PROJECT_DOC_MAX_BYTES, false)
    );
    assert_eq!(
        budget(Some(b"not toml [")),
        (DEFAULT_PROJECT_DOC_MAX_BYTES, false)
    );
    let env = Env::new();
    let read = read_agents_md(&env.home, Some(b"project_doc_max_bytes = 100\n"));
    assert_eq!((read.budget, read.budget_configured), (100, true));
}

#[cfg(unix)]
#[test]
fn agents_md_links_are_read_but_never_written_through() {
    let env = Env::new();
    let real = env.tmp.path().join("dotfiles/AGENTS.md");
    std::fs::create_dir_all(real.parent().unwrap()).unwrap();
    std::fs::write(&real, "shared instructions\n").unwrap();
    std::os::unix::fs::symlink(&real, env.home.agents_md()).unwrap();

    let read = read_agents_md(&env.home, None);
    assert_eq!(read.text.as_deref(), Some("shared instructions\n"));
    assert_eq!(read.link.as_deref(), Some(real.as_path()));
    assert!(read.read_only.is_some());
    for text in [Some("replaced\n"), None] {
        let err = write_agents_md(&env.home, &store(&env), write(text, read.sha256.as_deref()))
            .unwrap_err();
        assert!(matches!(err, Error::Conflict { .. }), "{err:?}");
    }
    assert_eq!(
        std::fs::read_to_string(&real).unwrap(),
        "shared instructions\n"
    );
    assert!(
        std::fs::symlink_metadata(env.home.agents_md())
            .unwrap()
            .file_type()
            .is_symlink()
    );

    // A dangling link is not written through either.
    std::fs::remove_file(&real).unwrap();
    let read = read_agents_md(&env.home, None);
    assert!(read.read_only.is_some() && read.text.is_none());
    let err = write_agents_md(&env.home, &store(&env), write(Some("new\n"), None)).unwrap_err();
    assert!(matches!(err, Error::Conflict { .. }), "{err:?}");
    assert!(!real.exists());
}

#[cfg(unix)]
#[test]
fn agents_md_keeps_its_mode() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::new();
    write_agents_md(&env.home, &store(&env), write(Some("new\n"), None)).unwrap();
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&env.home.agents_md()), 0o644);
    std::fs::set_permissions(env.home.agents_md(), std::fs::Permissions::from_mode(0o600)).unwrap();
    let sha = read_agents_md(&env.home, None).sha256;
    write_agents_md(
        &env.home,
        &store(&env),
        write(Some("newer\n"), sha.as_deref()),
    )
    .unwrap();
    assert_eq!(mode(&env.home.agents_md()), 0o600);
    // No staging files left behind.
    let leftovers: Vec<_> = std::fs::read_dir(env.home.root())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty());
}
