//! Gemini CLI against a loopback registry and fake Node/npm. Simulate
//! Unix paths even on Windows so no test touches the real registry PATH.

mod support;

use std::path::Path;
use std::sync::Arc;
use superba_core::{
    NetworkSettings, NoToolProgress, ToolId, ToolInstallKind, ToolOp, ToolRequest, ToolUpdater,
};
use superba_tools::locate::Overrides;
use superba_tools::platform::{Arch, Os, Platform};
use superba_tools::{NoHost, ToolManager};
use support::{Mock, Route, context, sources, write};

fn gemini() -> ToolId {
    ToolId::parse("gemini").expect("Gemini CLI must be a managed tool")
}

async fn setup(root: &Path) -> (Mock, ToolManager) {
    let mock = Mock::start().await;
    mock.route(
        "/npm/-/package/@google/gemini-cli/dist-tags",
        Route::ok(r#"{"latest":"0.74.1","preview":"0.75.0-preview.1"}"#),
    );
    let tm = ToolManager::with(
        &context(root, &[]),
        NetworkSettings::default(),
        Arc::new(NoHost),
        Platform::new(Os::Linux, Arch::X64),
        sources(&mock.base),
    );
    (mock, tm)
}

fn fake_npm(tm: &ToolManager) {
    let home = &tm.ctx().home;
    let node = home.join(if cfg!(windows) { "node.cmd" } else { "node" });
    let npm = home.join(if cfg!(windows) { "npm.cmd" } else { "npm" });
    #[cfg(unix)]
    {
        support::script(&node, "echo v20.0.0");
        support::script(
            &npm,
            r#"set -eu
[ "$2 $3" = "-g --prefix" ]
dir="$4/lib/node_modules/@google/gemini-cli"
if [ "$1" = uninstall ]; then
  [ "$5" = "@google/gemini-cli" ]
  /bin/rm "$dir/package.json" "$4/bin/gemini"
  exit 0
fi
[ "$1" = install ]
/bin/mkdir -p "$dir" "$4/bin"
printf '{"version":"%s"}\n' "${5#@google/gemini-cli@}" > "$dir/package.json"
printf '#!/bin/sh\nexit 0\n' > "$4/bin/gemini"
/bin/chmod +x "$4/bin/gemini""#,
        );
    }
    #[cfg(windows)]
    {
        write(&node, b"@echo v20.0.0\r\n");
        write(
            &npm,
            br#"@echo off
if not "%~2 %~3"=="-g --prefix" exit /b 1
set "dir=%~4\lib\node_modules\@google\gemini-cli"
if "%~1"=="uninstall" (
  if not "%~5"=="@google/gemini-cli" exit /b 1
  del "%dir%\package.json" "%~4\bin\gemini"
  exit /b 0
)
if not "%~1"=="install" exit /b 1
if not exist "%dir%" mkdir "%dir%"
if not exist "%~4\bin" mkdir "%~4\bin"
set "pkg=%~5"
echo {"version":"%pkg:@google/gemini-cli@=%"}>"%dir%\package.json"
echo gemini>"%~4\bin\gemini"
"#,
        );
    }
    Overrides::set(&tm.ctx().data, "node", Some(node)).unwrap();
    Overrides::set(&tm.ctx().data, "npm", Some(npm)).unwrap();
}

#[tokio::test]
async fn gemini_needs_node_and_npm_and_keeps_user_settings_across_upgrades() {
    let root = tempfile::tempdir().unwrap();
    let (_mock, tm) = setup(root.path()).await;
    let row = tm.row(gemini(), false).await.unwrap();
    assert_eq!(row.latest.as_deref(), Some("0.74.1"));
    assert!(!row.actions.install);
    assert!(
        row.notes
            .iter()
            .any(|n| n.text.key == "tools.gemini.needs_node")
    );
    fake_npm(&tm);
    let settings = tm.ctx().home.join(".gemini/settings.json");
    write(&settings, b"{\"keep\":true}");
    assert!(tm.row(gemini(), false).await.unwrap().actions.install);
    let install = ToolRequest::new(gemini(), ToolOp::Install);
    let report = tm.run(install, Arc::new(NoToolProgress)).await.unwrap();
    let bin = root.path().join("data/tools/gemini/npm/bin/gemini");
    assert_eq!(report.path.as_deref(), Some(bin.as_path()));
    assert_eq!(report.version.as_deref(), Some("0.74.1"));
    let row = tm.row(gemini(), false).await.unwrap();
    assert_eq!(row.primary().unwrap().kind, ToolInstallKind::NpmPrefix);
    assert!(row.primary().unwrap().by_superba);
    assert!(row.primary().unwrap().on_path);
    assert!(
        row.notes
            .iter()
            .any(|n| n.text.key == "tools.gemini.auto_update")
    );
    let mut update = ToolRequest::new(gemini(), ToolOp::Update);
    update.channel = Some("preview".into());
    tm.run(update, Arc::new(NoToolProgress)).await.unwrap();
    let row = tm.row(gemini(), false).await.unwrap();
    assert_eq!(row.channel.as_deref(), Some("preview"));
    assert_eq!(row.installed_version(), Some("0.75.0-preview.1"));
    Overrides::set(&tm.ctx().data, "npm", None).unwrap();
    let remove = ToolRequest::new(gemini(), ToolOp::Uninstall);
    tm.run(remove, Arc::new(NoToolProgress)).await.unwrap();
    assert!(!bin.exists());
    assert!(!tm.ctx().local_bin().join("gemini").exists());
    assert_eq!(std::fs::read(settings).unwrap(), b"{\"keep\":true}");
}

#[tokio::test]
async fn gemini_updates_and_removes_only_the_detected_global_prefix() {
    let root = tempfile::tempdir().unwrap();
    let (_mock, tm) = setup(root.path()).await;
    fake_npm(&tm);
    let prefix = tm.ctx().home.join("custom npm");
    let pkg = prefix.join("lib/node_modules/@google/gemini-cli");
    write(&pkg.join("package.json"), br#"{"version":"0.72.0"}"#);
    let entry = pkg.join("bundle/gemini.js");
    write(&entry, b"");
    Overrides::set(&tm.ctx().data, "gemini", Some(entry)).unwrap();
    let row = tm.row(gemini(), false).await.unwrap();
    assert_eq!(row.primary().unwrap().kind, ToolInstallKind::NpmGlobal);
    assert!(row.actions.update && row.actions.uninstall);
    let update = ToolRequest::new(gemini(), ToolOp::Update);
    tm.run(update, Arc::new(NoToolProgress)).await.unwrap();
    assert_eq!(
        tm.row(gemini(), false).await.unwrap().installed_version(),
        Some("0.74.1")
    );
    let mut remove = ToolRequest::new(gemini(), ToolOp::Uninstall);
    assert!(
        tm.run(remove.clone(), Arc::new(NoToolProgress))
            .await
            .is_err()
    );
    assert!(pkg.join("package.json").exists());
    remove.confirmed = true;
    tm.run(remove, Arc::new(NoToolProgress)).await.unwrap();
    assert!(!pkg.join("package.json").exists());
    assert!(!tm.ctx().tool_dir(gemini()).join("npm").exists());
}

#[tokio::test]
async fn an_incomplete_npm_update_keeps_the_previous_gemini_and_cleans_staging() {
    let root = tempfile::tempdir().unwrap();
    let (_mock, tm) = setup(root.path()).await;
    fake_npm(&tm);
    let install = ToolRequest::new(gemini(), ToolOp::Install);
    let bin = tm
        .run(install, Arc::new(NoToolProgress))
        .await
        .unwrap()
        .path
        .unwrap();
    // Even if npm exits successfully, the missing new package must fail verification.
    let node = Overrides::get(&tm.ctx().data, "node").unwrap();
    Overrides::set(&tm.ctx().data, "npm", Some(node)).unwrap();
    let mut update = ToolRequest::new(gemini(), ToolOp::Update);
    update.version = Some("0.75.0".into());
    assert!(tm.run(update, Arc::new(NoToolProgress)).await.is_err());
    assert!(bin.is_file());
    assert_eq!(
        tm.row(gemini(), false).await.unwrap().installed_version(),
        Some("0.74.1")
    );
    assert_eq!(
        std::fs::read_dir(tm.ctx().tool_dir(gemini()))
            .unwrap()
            .count(),
        1
    );
}

#[tokio::test]
async fn a_homebrew_formula_is_not_updated_as_global_npm() {
    let root = tempfile::tempdir().unwrap();
    let (_mock, tm) = setup(root.path()).await;
    fake_npm(&tm);
    let entry = root.path().join(
        "Cellar/gemini-cli/0.73.0/libexec/lib/node_modules/@google/gemini-cli/bundle/gemini.js",
    );
    write(&entry, b"");
    Overrides::set(&tm.ctx().data, "gemini", Some(entry)).unwrap();
    let row = tm.row(gemini(), false).await.unwrap();
    assert_eq!(row.primary().unwrap().kind, ToolInstallKind::Homebrew);
    assert_eq!(row.updater, ToolUpdater::PackageManager);
    assert!(!row.actions.install && !row.actions.update && !row.actions.uninstall);
}
