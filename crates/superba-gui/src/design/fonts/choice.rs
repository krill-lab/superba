//! The interface font the user picks in Preferences → Appearance: which
//! installed families are offered, and the faces of the chosen one.

use std::collections::BTreeSet;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use skrifa::{FontRef, MetadataProvider};

use super::{FontReport, pick_cjk_families};

/// Interface fonts without Chinese glyphs that are offered when installed (the
/// system's Chinese font stays behind them).
const LATIN_FAMILIES: &[&str] = &[
    "Segoe UI",
    "Segoe UI Variable",
    "SF Pro",
    "SF Pro Text",
    "Helvetica Neue",
    "Helvetica",
    "Arial",
    "Verdana",
    "Tahoma",
    "Inter",
    "Roboto",
    "Ubuntu",
    "Cantarell",
    "Noto Sans",
    "Open Sans",
    "DejaVu Sans",
    "Liberation Sans",
];

/// `report` with the installed family `choice` in front, if it has a regular
/// face.
pub fn choose(report: FontReport, choice: Option<&str>) -> FontReport {
    let Some(family) = choice else { return report };
    let mut db = fontdb::Database::new();
    for path in super::candidate_paths() {
        if path.is_file() {
            let _ = db.load_font_file(&path);
        }
    }
    let mut ui = pick_cjk_families(&db, &[family]);
    if ui.cjk_regular.is_none() {
        db.load_system_fonts();
        ui = pick_cjk_families(&db, &[family]);
    }
    let Some(regular) = &ui.cjk_regular else {
        tracing::warn!(family, "the chosen interface font is not installed");
        return report;
    };
    let chinese =
        std::fs::read(&regular.path).is_ok_and(|bytes| covers(&bytes, regular.index, "中文国"));
    let base = if chinese { ui.clone() } else { report };
    FontReport {
        ui: Some(Box::new(ui)),
        ..base
    }
}

fn covers(bytes: &[u8], index: u32, sample: &str) -> bool {
    FontRef::from_index(bytes, index).is_ok_and(|font| {
        let map = font.charmap();
        sample.chars().all(|c| map.map(c).is_some())
    })
}

/// The families offered, by name; `None` while the first call's background
/// scan of the system fonts runs (it repaints `ctx` at its end).
pub fn installed_families(ctx: &egui::Context) -> Option<&'static [String]> {
    static FAMILIES: OnceLock<Vec<String>> = OnceLock::new();
    static STARTED: AtomicBool = AtomicBool::new(false);
    if let Some(found) = FAMILIES.get() {
        return Some(found);
    }
    if !STARTED.swap(true, Ordering::Relaxed) {
        let ctx = ctx.clone();
        let scan = move || {
            let mut db = fontdb::Database::new();
            for path in super::candidate_paths() {
                if path.is_file() {
                    let _ = db.load_font_file(&path);
                }
            }
            db.load_system_fonts();
            let _ = FAMILIES.set(offered(&db));
            ctx.request_repaint();
        };
        if let Err(error) = std::thread::Builder::new()
            .name("font-list".into())
            .spawn(scan)
        {
            tracing::warn!(%error, "could not list the installed fonts");
        }
    }
    None
}

/// Families of `db` fit for the interface: a regular upright face with Latin
/// letters that is not monospaced, and Chinese (or one of [`LATIN_FAMILIES`]).
pub(super) fn offered(db: &fontdb::Database) -> Vec<String> {
    let mut out = BTreeSet::new();
    for face in db.faces() {
        let Some((family, _)) = face.families.first() else {
            continue;
        };
        if face.style != fontdb::Style::Normal
            || !(300..=500).contains(&face.weight.0)
            || face.monospaced
            || family.starts_with(['.', '@'])
            || out.contains(family)
        {
            continue;
        }
        let latin = LATIN_FAMILIES.contains(&family.as_str());
        let fits = db.with_face_data(face.id, |bytes, index| {
            covers(bytes, index, "Aag09") && (latin || covers(bytes, index, "中文国"))
        });
        if fits == Some(true) {
            out.insert(family.clone());
        }
    }
    out.into_iter().collect()
}
