//! Windows discovery under a temporary search root must ignore the host registry.

mod support;

use std::sync::Arc;

use superba_core::{NetworkSettings, ToolId};
use superba_tools::locate::Source;
use superba_tools::platform::{Arch, Os, Platform};
use superba_tools::{NoHost, Sources, ToolManager};

#[tokio::test]
async fn isolated_windows_search_keeps_explicit_paths_and_ignores_registered_apps() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("custom-bin");
    let tm = ToolManager::with(
        &support::context(root.path(), &[&bin]),
        NetworkSettings {
            online_checks: false,
            ..Default::default()
        },
        Arc::new(NoHost),
        Platform::new(Os::Windows, Arch::X64),
        Sources::default(),
    );
    let dirs = tm.ctx().search().dirs;
    assert!(dirs.contains(&(Source::Path, bin)));
    assert!(!dirs.iter().any(|(src, _)| *src == Source::SystemPath));

    for id in [ToolId::Workbuddy, ToolId::WorkbuddyAi, ToolId::Zcode] {
        let row = tm.row(id, false).await.unwrap();
        assert!(
            row.installs.is_empty(),
            "{id:?} came from the host registry"
        );
    }
}
