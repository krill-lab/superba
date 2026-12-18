//! The hook in Superba's shell blocks, run in real shells (each test is
//! skipped when its shell is not installed). Codex reads
//! `CODEX_AUTHAPI_BASE_URL` only from its environment, and a personal access
//! token without it sends Codex to the sign-in screen, so a terminal that was
//! open before a switch must pick the value up without being reopened.
//!
//! Each test applies values with the persister and keeps a copy of the rc file
//! and the `shell-env` file after every step; a shell script then sources the
//! first rc copy (a terminal opened at that point) and swaps the `shell-env`
//! copies under it (the switches that follow), calling the hook as a prompt
//! would.
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use superba_config::{EnvPlatform, MemoryNativeEnv, ShellEnvPersister};
use superba_core::{DataDir, EnvOp, EnvPersister, LocalContext, MapEnv};
use tempfile::TempDir;

const VAR: &str = "CODEX_AUTHAPI_BASE_URL";
const VALUE: &str = "https://api.kbsfdxc.net";
const NEXT: &str = "https://api-slb.kbsfdxc.net";

fn find(shell: &str) -> Option<PathBuf> {
    ["/bin", "/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"]
        .iter()
        .map(|d| Path::new(d).join(shell))
        .find(|p| p.is_file())
}

/// Copies of the rc file and of `shell-env` after each applied step.
struct Stages {
    tmp: TempDir,
    shell_env: PathBuf,
    rc: Vec<PathBuf>,
    env: Vec<PathBuf>,
}

/// Apply `ops` for a login shell `shell`, keeping copies of `rc` (relative to
/// the home) and of `shell-env` after each one.
async fn stages(shell: &str, rc: &str, ops: &[EnvOp]) -> Stages {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    if rc.contains("fish") {
        fs::create_dir_all(home.join(".config/fish")).unwrap();
    }
    let ctx = LocalContext::new(
        home.clone(),
        DataDir::new(tmp.path().join("data dir")),
        Arc::new(MapEnv::new().with("SHELL", shell)),
    );
    let persister = ShellEnvPersister::with_platform(
        ctx.clone(),
        EnvPlatform::Linux,
        Arc::new(MemoryNativeEnv::new()),
    );
    let shell_env = ctx.data_dir.shell_env_file();
    let (mut rcs, mut envs) = (Vec::new(), Vec::new());
    for (i, op) in ops.iter().enumerate() {
        let plan = persister.plan(VAR, op.clone()).await.unwrap();
        persister.apply(&plan).await.unwrap();
        let rc_copy = tmp.path().join(format!("rc{i}"));
        let env_copy = tmp.path().join(format!("env{i}"));
        fs::copy(home.join(rc), &rc_copy).unwrap();
        fs::copy(&shell_env, &env_copy).unwrap();
        rcs.push(rc_copy);
        envs.push(env_copy);
    }
    Stages {
        tmp,
        shell_env,
        rc: rcs,
        env: envs,
    }
}

fn set(value: &str) -> EnvOp {
    EnvOp::Set {
        value: value.into(),
        take_over_foreign: false,
    }
}

/// The three switches of every test: PAT on one line, PAT on another line,
/// back to an API key.
fn switches() -> Vec<EnvOp> {
    vec![set(VALUE), set(NEXT), EnvOp::Clear]
}

/// Run `script` with `shell args…`, in an empty environment plus `env`.
fn run(shell: &Path, args: &[&str], script: &str, s: &Stages, env: &[(&str, &str)]) -> String {
    let mut cmd = Command::new(shell);
    cmd.args(args)
        .arg(script)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", s.tmp.path().join("home"))
        .env("F", &s.shell_env)
        .envs(env.iter().copied());
    for (i, (rc, e)) in s.rc.iter().zip(&s.env).enumerate() {
        cmd.env(format!("RC{i}"), rc).env(format!("S{i}"), e);
    }
    let out = cmd.output().unwrap();
    // An interactive bash without a terminal says it has no job control.
    let stderr: String = String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter(|l| !l.contains("job control") && !l.contains("terminal process group"))
        .collect();
    assert!(
        out.status.success() && stderr.trim().is_empty(),
        "{} {args:?} failed: {stderr}",
        shell.display()
    );
    String::from_utf8(out.stdout).unwrap()
}

/// POSIX shells: a terminal opened after the first switch follows the next
/// ones; a value set by hand stays; a terminal opened while the value was
/// cleared (only the hook in the block) picks up the next switch; at start the
/// file's value wins over an inherited one, as the block's export always did.
fn posix_follows(shell: &Path, args: &[&str], s: &Stages) {
    let show = |n: &str| format!(r#"echo "{n}=${{{VAR}-unset}}""#);
    let script = [
        r#"cp "$S0" "$F"; . "$RC0""#.to_owned(),
        show("opened"),
        r#"cp "$S1" "$F"; _superba_env"#.into(),
        show("line"),
        r#"cp "$S2" "$F"; _superba_env"#.into(),
        show("cleared"),
        r#"cp "$S1" "$F"; _superba_env"#.into(),
        show("again"),
        format!("{VAR}=mine; export {VAR}"),
        r#"cp "$S0" "$F"; _superba_env"#.into(),
        show("own"),
        r#"cp "$S2" "$F"; _superba_env"#.into(),
        show("own_cleared"),
    ]
    .join("\n");
    assert_eq!(
        run(shell, args, &script, s, &[]),
        format!(
            "opened={VALUE}\nline={NEXT}\ncleared=unset\nagain={NEXT}\nown=mine\nown_cleared=mine\n"
        )
    );

    let script = [
        r#"cp "$S2" "$F"; . "$RC2""#.to_owned(),
        show("api_key"),
        r#"cp "$S1" "$F"; _superba_env"#.into(),
        show("switched"),
    ]
    .join("\n");
    assert_eq!(
        run(shell, args, &script, s, &[]),
        format!("api_key=unset\nswitched={NEXT}\n")
    );

    let inherited = [(VAR, "https://stale.example")];
    let script = format!("cp \"$S1\" \"$F\"; . \"$RC1\"\n{}", show("start"));
    assert_eq!(
        run(shell, args, &script, s, &inherited),
        format!("start={NEXT}\n")
    );
    // Cleared: an inherited value is not the hook's to unset.
    let script = format!("cp \"$S2\" \"$F\"; . \"$RC2\"\n{}", show("start"));
    assert_eq!(
        run(shell, args, &script, s, &inherited),
        "start=https://stale.example\n"
    );
}

#[tokio::test]
async fn bash_follows_switches_and_registers_its_prompt_hook() {
    let Some(bash) = find("bash") else { return };
    let s = stages("/bin/bash", ".bashrc", &switches()).await;
    posix_follows(&bash, &["--norc", "--noprofile", "-c"], &s);
    // An interactive shell runs the hook before every prompt, once.
    let script = r#". "$RC0"; . "$RC0"; printf '%s\n' "$PROMPT_COMMAND""#;
    let pc = run(
        &bash,
        &["--norc", "--noprofile", "-ic"],
        script,
        &s,
        &[("PROMPT_COMMAND", "history -a")],
    );
    assert_eq!(pc, "_superba_env;history -a\n");
}

#[tokio::test]
async fn posix_sh_profile_takes_the_values_at_start() {
    let Some(sh) = find("sh") else { return };
    let s = stages("/bin/sh", ".profile", &switches()).await;
    posix_follows(&sh, &["-c"], &s);
}

#[tokio::test]
async fn zsh_follows_switches_and_registers_prompt_and_command_hooks() {
    let Some(zsh) = find("zsh") else { return };
    let s = stages("/bin/zsh", ".zshenv", &switches()).await;
    posix_follows(&zsh, &["-f", "-c"], &s);
    let script = r#". "$RC0"; print -r -- $precmd_functions / $preexec_functions"#;
    assert_eq!(
        run(&zsh, &["-f", "-i", "-c"], script, &s, &[]),
        "_superba_env / _superba_env\n"
    );
    // Users with warn_create_global or no_unset get no warnings or errors.
    let script = r#"setopt warn_create_global no_unset; cp "$S0" "$F"; . "$RC0"; cp "$S1" "$F"; _superba_env; cp "$S2" "$F"; _superba_env; print -r -- ${CODEX_AUTHAPI_BASE_URL-unset}"#;
    assert_eq!(run(&zsh, &["-f", "-c"], script, &s, &[]), "unset\n");
}

#[tokio::test]
async fn fish_follows_switches() {
    let Some(fish) = find("fish") else { return };
    let s = stages(
        "/usr/bin/fish",
        ".config/fish/conf.d/superba.fish",
        &switches(),
    )
    .await;
    let show = |n: &str| format!("set -q {VAR}; and echo {n}=${VAR}; or echo {n}=unset");
    let script = [
        "cp $S0 $F; source $RC0".to_owned(),
        show("opened"),
        "cp $S1 $F; _superba_env".into(),
        show("line"),
        "cp $S2 $F; _superba_env".into(),
        show("cleared"),
        "cp $S1 $F; _superba_env".into(),
        show("again"),
        format!("set -gx {VAR} mine"),
        "cp $S0 $F; _superba_env".into(),
        show("own"),
        "cp $S2 $F; _superba_env".into(),
        show("own_cleared"),
        "functions --handlers-type generic | string match -q '*_superba_env*'; and echo handlers"
            .into(),
    ]
    .join("\n");
    assert_eq!(
        run(&fish, &["--no-config", "-c"], &script, &s, &[]),
        format!(
            "opened={VALUE}\nline={NEXT}\ncleared=unset\nagain={NEXT}\nown=mine\nown_cleared=mine\nhandlers\n"
        )
    );
}

/// The `shell-env` file follows the persisted values: a value per switch, an
/// empty one after a clear, gone after a restore.
#[tokio::test]
async fn shell_env_file_follows_set_clear_and_restore() {
    let restore = EnvOp::RestoreBaseline {
        snapshots: Vec::new(),
        legacy_lines: Vec::new(),
    };
    let s = stages("/bin/bash", ".bashrc", &switches()).await;
    let read = |p: &Path| fs::read_to_string(p).unwrap();
    assert_eq!(read(&s.env[0]), format!("{VAR}={VALUE}\n"));
    assert_eq!(read(&s.env[1]), format!("{VAR}={NEXT}\n"));
    assert_eq!(read(&s.env[2]), format!("{VAR}=\n"));

    let tmp = tempfile::tempdir().unwrap();
    let ctx = LocalContext::new(
        tmp.path().join("home"),
        DataDir::new(tmp.path().join("data")),
        Arc::new(MapEnv::new().with("SHELL", "/bin/bash")),
    );
    fs::create_dir_all(&ctx.home_dir).unwrap();
    let persister = ShellEnvPersister::with_platform(
        ctx.clone(),
        EnvPlatform::Linux,
        Arc::new(MemoryNativeEnv::new()),
    );
    for op in [set(VALUE), restore] {
        let plan = persister.plan(VAR, op).await.unwrap();
        persister.apply(&plan).await.unwrap();
    }
    assert!(!ctx.data_dir.shell_env_file().exists());
    assert!(!ctx.home_dir.join(".bashrc").exists());
}
