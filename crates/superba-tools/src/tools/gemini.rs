//! Gemini CLI. New installs use a private npm prefix. An existing global
//! npm install stays in its own prefix. Homebrew disabled its `gemini-cli`
//! formula, so never offer it for installation or treat its libexec as npm.

use std::path::{Path, PathBuf};
use std::time::Duration;

use superba_core::{
    Error, Notice, Result, Timestamp, ToolId, ToolInstallKind, ToolOp, ToolReport, ToolStage,
    ToolUpdater,
};

use super::common::{self, install, text};
use crate::platform::Os;
use crate::state::InstalledRecord;
use crate::{Ctx, Detected, Op, fsx, version::Version};

/// Official npm package.
pub const PACKAGE: &str = "@google/gemini-cli";
/// Optional native dependencies for the terminal and system keychain.
pub const ALLOW_SCRIPTS: &str = "node-pty,@github/keytar";
/// Minimum Node.js version declared in the package's engines.
pub const MIN_NODE: (u64, u64) = (20, 0);

fn prefix(cx: &Ctx) -> PathBuf {
    cx.tool_dir(ToolId::Gemini).join("npm")
}

/// A global npm install, not a project-local node_modules or a Homebrew copy.
fn global(path: &Path, os: Os) -> Option<(PathBuf, PathBuf)> {
    let (dir, prefix) = common::npm_package_of(path, PACKAGE, os)?;
    // A project can have exactly the same node_modules layout as a Windows
    // global prefix. Only the global prefix has the npm command at its root.
    if os == Os::Windows && !common::same_file(path, &common::npm_bin(&prefix, "gemini", os), os) {
        return None;
    }
    let expected = common::npm_package_dir(&prefix, PACKAGE, os);
    (dir.join("package.json").is_file() && common::same_file(&dir, &expected, os))
        .then_some((dir, prefix))
}

/// Read package metadata without launching Gemini or opening its settings.
pub async fn detect(cx: &Ctx) -> Detected {
    let os = cx.platform.os;
    let mut det = Detected::default();
    let prefix = prefix(cx);
    let pkg = common::npm_package_dir(&prefix, PACKAGE, os);
    let bin = common::npm_bin(&prefix, "gemini", os);
    let launcher = cx.local_bin().join("gemini");
    let found = cx.which("gemini");
    let own = pkg.join("package.json").is_file();
    let active = own
        && found.as_ref().is_some_and(|path| {
            common::same_file(path, &bin, os)
                || (common::same_file(path, &launcher, os) && fsx::is_own_launcher(&launcher))
        });
    if let Some(path) = found.filter(|_| !active) {
        let (kind, version) = if let Some((name, false, v)) = common::homebrew_of(&path)
            && name == "gemini-cli"
        {
            (ToolInstallKind::Homebrew, Some(v))
        } else if let Some((dir, _)) = global(&path, os) {
            (ToolInstallKind::NpmGlobal, common::package_version(&dir))
        } else {
            (ToolInstallKind::Other, None)
        };
        det.installs.push(install(path, kind, version, false, true));
    }
    if own {
        det.installs.push(install(
            bin,
            ToolInstallKind::NpmPrefix,
            common::package_version(&pkg),
            true,
            active,
        ));
    }
    let kind = det.installs.first().map(|i| i.kind);
    if matches!(
        kind,
        Some(ToolInstallKind::Homebrew | ToolInstallKind::Other)
    ) {
        det.updater = Some(ToolUpdater::PackageManager);
        det.channels = Some(Vec::new());
        det.notes.push(Notice::info(text(
            "tools.gemini.external",
            "Use the original installer to manage this copy of Gemini CLI.",
        )));
        return det;
    }
    let npm = cx.which("npm").is_some();
    let ready = npm
        && common::node_version(cx)
            .await
            .is_some_and(|v| common::node_ok(&v, MIN_NODE));
    if !ready {
        let reason = text(
            "tools.gemini.needs_node",
            "Installing or updating Gemini CLI requires Node.js 20 or newer and npm.",
        );
        det.blocked = Some(reason.clone());
        det.notes.push(Notice::warning(reason));
    }
    if let Some(i) = det
        .installs
        .first()
        .filter(|i| i.kind == ToolInstallKind::NpmGlobal)
    {
        det.updater = Some(ToolUpdater::PackageManager);
        det.uninstall_cautions.push(text(
            "tools.gemini.caution_npm_uninstall",
            "This removes the global npm installation of Gemini CLI at {path}. Your settings and sessions are kept.",
        ).arg("path", superba_core::paths::display_path(&i.path)));
    } else {
        det.notes.push(Notice::info(text(
            "tools.gemini.auto_update",
            "Gemini CLI's own updater can install another copy in your default npm prefix. To use only this copy, turn off auto-updates in Gemini CLI.",
        )));
        det.path_hint = cx.path_hint(&cx.local_bin());
    }
    det.can_update = ready && kind.is_some();
    det.can_uninstall = kind == Some(ToolInstallKind::NpmPrefix)
        || (kind == Some(ToolInstallKind::NpmGlobal) && npm);
    det
}

fn exact_version(raw: &str) -> Result<String> {
    let v = raw.trim().trim_start_matches('v');
    Version::parse(v)
        .filter(|p| p.nums.len() == 3 && p.to_string() == v)
        .map(|_| v.to_owned())
        .ok_or_else(|| Error::invalid(format!("expected an exact Gemini CLI version, got `{v}`")))
}

/// The selected release channel on npm.
pub async fn latest(cx: &Ctx, channel: &str) -> Result<String> {
    exact_version(&super::dsh::npm_dist_tag(cx, PACKAGE, channel).await?)
}

/// Install or update into the selected prefix, or remove only that copy.
pub async fn run(op: &Op<'_>) -> Result<ToolReport> {
    let cx = op.cx;
    let os = cx.platform.os;
    let remove = op.req.op == ToolOp::Uninstall;
    let private = prefix(cx);
    let staging;
    let (dest, managed) = match op.det.installs.first() {
        Some(i) if i.kind == ToolInstallKind::NpmGlobal => {
            let (pkg, dir) = global(&i.path, os)
                .ok_or_else(|| Error::invalid("cannot identify the Gemini CLI npm prefix"))?;
            if !pkg
                .parent()
                .and_then(Path::parent)
                .is_some_and(common::writable)
            {
                return Err(Error::Unsupported {
                    what: format!("changing the system npm install in {}", dir.display()),
                });
            }
            (dir, false)
        }
        Some(i) if i.kind == ToolInstallKind::NpmPrefix && remove => {
            op.check_cancel()?;
            op.stage(ToolStage::Removing, None);
            fsx::remove_dir(&private)?;
            common::unexpose(op)?;
            op.record(|s| s.installed = None)?;
            return Ok(op.report(None, None, Vec::new()));
        }
        Some(i) if i.kind != ToolInstallKind::NpmPrefix => {
            return Err(Error::Unsupported {
                what: "changing this Gemini CLI install".into(),
            });
        }
        _ => {
            // Keep the working copy until npm produced the expected package and shim.
            let base = cx.tool_dir(ToolId::Gemini);
            std::fs::create_dir_all(&base).map_err(|e| Error::io(&base, &e))?;
            staging = tempfile::Builder::new()
                .prefix(".npm-")
                .tempdir_in(&base)
                .map_err(|e| Error::io(&base, &e))?;
            (staging.path().to_path_buf(), true)
        }
    };
    let npm = cx
        .which("npm")
        .ok_or_else(|| Error::invalid("npm is not on PATH"))?;
    let cmd = cx
        .cmd(npm)
        .args([
            if remove { "uninstall" } else { "install" },
            "-g",
            "--prefix",
        ])
        .args([&dest])
        .timeout(Duration::from_secs(20 * 60));
    let pkg = common::npm_package_dir(&dest, PACKAGE, os);
    if remove {
        op.run_ok(&cmd.args([PACKAGE]), ToolStage::Removing).await?;
        if pkg.join("package.json").exists() {
            return Err(Error::Process {
                message: "npm did not remove Gemini CLI".into(),
            });
        }
        return Ok(op.report(None, None, Vec::new()));
    }
    let v = match &op.req.version {
        Some(v) => exact_version(v)?,
        None => {
            op.stage(ToolStage::Resolving, Some(op.channel.clone()));
            latest(cx, &op.channel).await?
        }
    };
    let cmd = cmd
        .args([
            format!("{PACKAGE}@{v}"),
            format!("--allow-scripts={ALLOW_SCRIPTS}"),
        ])
        .args(["--no-fund", "--no-audit"]);
    op.run_ok(&cmd, ToolStage::Installing).await?;
    op.stage(ToolStage::Checking, None);
    if common::package_version(&pkg).as_deref() != Some(&v)
        || !crate::run::is_executable(&common::npm_bin(&dest, "gemini", os))
    {
        return Err(Error::Process {
            message: format!("npm did not install Gemini CLI {v} in {}", dest.display()),
        });
    }
    let bin = common::npm_bin(if managed { &private } else { &dest }, "gemini", os);
    let mut notes = Vec::new();
    if managed {
        op.check_cancel()?;
        common::swap_dir(&dest, &private, "Gemini CLI")?;
        notes = common::expose(op, "gemini", &bin, &private)?;
        op.record(|s| {
            s.installed = Some(InstalledRecord {
                kind: ToolInstallKind::NpmPrefix,
                version: v.clone(),
                path: bin.clone(),
                at: Timestamp::now(),
            });
        })?;
    }
    Ok(op.report(Some(v), Some(bin), notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_only_manages_a_global_npm_shim_at_the_prefix() {
        let root = tempfile::tempdir().unwrap();
        let pkg = common::npm_package_dir(root.path(), PACKAGE, Os::Windows);
        std::fs::create_dir_all(pkg.join("bundle")).unwrap();
        std::fs::write(pkg.join("package.json"), "{}").unwrap();
        let entry = pkg.join("bundle/gemini.js");
        std::fs::write(&entry, "").unwrap();
        assert!(global(&entry, Os::Windows).is_none());
        let shim = root.path().join("gemini.cmd");
        std::fs::write(&shim, "").unwrap();
        assert_eq!(
            global(&shim, Os::Windows),
            Some((pkg, root.path().to_owned()))
        );
        let other = root.path().join("other.cmd");
        std::fs::write(&other, "").unwrap();
        assert!(global(&other, Os::Windows).is_none());
    }
}
