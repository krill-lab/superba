//! Prices of the cost estimates. Since user requirement 115 the price table,
//! the ratios and calibration are edited on the Models page
//! (`pages::models::prices`); this module keeps the shared pieces and the
//! Usage page's calibration dialog. Originally (路由 page → 价格): the price table in use (public
//! list prices from Superba's feeds), a ratio per provider (relays usually sell
//! at a fraction of list price; default × 1) for every key-based provider, in
//! the router or not (costs of requests from Codex's session files use it too,
//! review ux-visual #4) and, for providers with a usage API
//! (Krill), "calibrate from billing": ratio = billed / estimate at list price
//! (× 1, from the logged tokens) over the days of the last 7 that the router
//! logged in full ([`compare`]), within the range typed ratios have, shown
//! before it is saved. Per-model absolute prices are edited on the
//! Models page. Every cost in the log is an estimate (`≈`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use egui::{Align, Layout, Ui};

use crate::design::tokens::{size, space};
use crate::design::widgets::Table;
use superba_core::{
    AccountRequest, Error, FeedsStatus, Multiplier, PriceSettings, PriceTable, ProfileId,
    RequestQuery, RequestRow, RequestSort, RequestSortKey, RequestSource, RequestStatus, Result,
    RouterStatsSettings, SwitchService, Timestamp, UsageQuery, UsageReport, Usd,
};
use superba_models::price::{self, PriceBasis, UsageTokens, source_label};

use super::db::Loader;
use super::requests::{DASH, cost_text};
use super::{Dialog, State};
use crate::design::widgets::info_card::InfoLine;
use crate::design::widgets::{Button, Text, dialog_body};
use crate::i18n::Tr;
use crate::pages::{Action, Cx, error_text};

/// Days compared with billing.
pub const CALIBRATION_DAYS: u32 = 7;

/// The lines of the detail pane's cost card: the estimate, what it is based on
/// (OpenAI's list price with the date it was read and its source page, or the
/// price set on the Models page), and for a request without a cost why there
/// is none ("no official price; set one in Models").
pub fn cost_lines(tr: &Tr, row: &RequestRow) -> Vec<InfoLine> {
    // Short lines (cards are a third of the pane wide); the full wording is the
    // hover text.
    let line = |value: String, tip: Option<String>| InfoLine {
        value,
        tooltip: tip,
        ..InfoLine::default()
    };
    let Some(cost) = row.cost else {
        let why = if let Some(tool) = row.source.imported_from() {
            line(
                tr.f("requests.tip.unpriced_imported", &[("tool", &tool.name())]),
                None,
            )
        } else if row.input_tokens.is_some() || row.output_tokens.is_some() {
            line(
                tr.t("requests.detail.unpriced"),
                Some(tr.t("requests.tip.unpriced")),
            )
        } else if row.status == RequestStatus::Cancelled {
            line(tr.t("requests.tip.cancelled_cost"), None)
        } else {
            line(tr.t("requests.detail.no_usage"), None)
        };
        return vec![line(DASH.to_owned(), None), why];
    };
    if let Some(tool) = row.source.imported_from() {
        return vec![
            line(cost_text(Some(cost)), None),
            line(
                tr.f("requests.tip.cost_imported", &[("tool", &tool.name())]),
                None,
            ),
        ];
    }
    let mut lines = vec![line(cost_text(Some(cost)), Some(tr.t("requests.tip.cost")))];
    match row.price_rev.as_deref().and_then(PriceBasis::parse) {
        Some(PriceBasis::Override) => lines.push(line(
            tr.t("requests.detail.price_override"),
            Some(tr.t("requests.detail.price_override_tip")),
        )),
        Some(PriceBasis::List { rev, source }) => {
            lines.push(if rev.is_empty() {
                line(tr.t("requests.tip.cost"), None)
            } else {
                line(
                    tr.f("requests.detail.price_list", &[("rev", &rev)]),
                    Some(tr.t("requests.tip.cost")),
                )
            });
            if let Some(url) = source {
                lines.push(InfoLine {
                    label: Some(tr.t("requests.detail.price_source")),
                    value: source_label(&url),
                    tooltip: Some(url),
                    ..InfoLine::default()
                });
            }
        }
        None => lines.push(line(tr.t("requests.tip.cost"), None)),
    }
    lines
}

/// The ratio of `profile` in effect (× 1 when not set, or when the stored one
/// is out of range, [`PriceSettings::ratio`]).
pub fn ratio_of(stats: &RouterStatsSettings, profile: &ProfileId) -> Multiplier {
    stats.prices.ratio(profile)
}

/// `stats` with the ratio of `profile` set (× 1 removes the entry). Stored
/// ratios that are out of range (ignored anyway) are dropped on the way.
pub fn with_ratio(
    stats: &RouterStatsSettings,
    profile: &ProfileId,
    ratio: Multiplier,
) -> RouterStatsSettings {
    let mut next = stats.clone();
    next.prices
        .ratio_by_profile
        .retain(|_, r| PriceSettings::is_valid_ratio(*r));
    if ratio == Multiplier::ONE {
        next.prices.ratio_by_profile.remove(profile);
    } else {
        next.prices.ratio_by_profile.insert(profile.clone(), ratio);
    }
    next
}

/// Parse a ratio typed by the user: `0.3`, `×0.3`, `x 0.3`, `30%`. Must be
/// within [`PriceSettings::MIN_RATIO`]..=[`PriceSettings::MAX_RATIO`] (above 0,
/// at most 100).
pub fn parse_ratio(text: &str) -> Option<Multiplier> {
    let t = text.trim().trim_start_matches(['×', 'x', 'X']).trim();
    let value = match t.strip_suffix('%') {
        Some(p) => p.trim().parse::<f64>().ok()? / 100.0,
        None => t.parse::<f64>().ok()?,
    };
    (value > 0.0)
        .then(|| Multiplier::from_f64(value))
        .flatten()
        .filter(|m| PriceSettings::is_valid_ratio(*m))
}

/// Fewest priced router requests on the compared days for a suggestion.
pub const MIN_CALIBRATION_REQUESTS: u64 = 20;

/// Smallest estimate at list price (× 1) on the compared days for a
/// suggestion: below it the bill's rounding alone moves the ratio.
pub const MIN_CALIBRATION_ESTIMATE: Usd = Usd::from_micros(1_000_000);

/// Pages of router rows read for one comparison at most
/// ([`CALIBRATION_PAGE_ROWS`] each).
const CALIBRATION_PAGES: usize = 20;

/// Rows per page (the request log's own limit).
const CALIBRATION_PAGE_ROWS: u32 = 10_000;

/// What a billing comparison suggests.
#[derive(Clone, Debug, PartialEq)]
pub enum Suggestion {
    /// Billed ÷ estimate at list price, within the valid range.
    Ratio(Multiplier),
    /// No bill, or no router request, on any day that can be compared.
    NoData,
    /// Fewer than [`MIN_CALIBRATION_REQUESTS`] requests or an estimate below
    /// [`MIN_CALIBRATION_ESTIMATE`] on the compared days.
    TooLittle,
    /// Billed ÷ estimate (the value) is outside
    /// [`PriceSettings::MIN_RATIO`]..=[`PriceSettings::MAX_RATIO`]: the bill
    /// and the log do not describe the same requests.
    OutOfRange(f64),
}

/// The suggestion for a bill of `billed` against `estimated` at list price
/// (× 1, never the costs stored with the old ratio, so calibrating again does
/// not compound) over `requests` priced requests of the same days.
pub fn suggest(billed: Usd, estimated: Usd, requests: u64) -> Suggestion {
    if billed.micros() <= 0 || estimated.micros() <= 0 || requests == 0 {
        return Suggestion::NoData;
    }
    if requests < MIN_CALIBRATION_REQUESTS || estimated < MIN_CALIBRATION_ESTIMATE {
        return Suggestion::TooLittle;
    }
    let ratio = billed.as_dollars() / estimated.as_dollars();
    match Multiplier::from_f64((ratio * 1e4).round() / 1e4)
        .filter(|m| PriceSettings::is_valid_ratio(*m))
    {
        Some(m) => Suggestion::Ratio(m),
        None => Suggestion::OutOfRange(ratio),
    }
}

/// Cost of a logged request at list price (× 1): its tokens and answered
/// service tier at `profile`'s price (its own price for the model, else the
/// table's), whatever ratio its stored cost was computed with. `None` without
/// usage or a price.
pub fn list_cost(
    row: &RequestRow,
    profile: &ProfileId,
    table: &PriceTable,
    settings: &PriceSettings,
) -> Option<Usd> {
    let input = row.input_tokens?;
    let entry = [&row.model, &row.upstream_model, &row.response_model]
        .into_iter()
        .flatten()
        .find_map(|m| price::lookup(table, settings, profile, m).ok().flatten())?;
    let tokens = UsageTokens {
        input,
        cached: row.cached_tokens.unwrap_or(0),
        cache_write: row.cache_write_tokens.unwrap_or(0),
        output: row.output_tokens.unwrap_or(0),
        at_ms: Some(row.started_at.as_millis()),
        ..UsageTokens::default()
    };
    price::cost(
        &entry,
        &tokens,
        row.service_tier_answered.as_deref(),
        Multiplier::ONE,
    )
    .ok()
}

/// One UTC day of a billing comparison.
#[derive(Clone, Debug, PartialEq)]
pub struct CalibrationDay {
    /// `YYYY-MM-DD` (UTC, the usage API's daily buckets).
    pub day: String,
    /// The router's requests of the day at list price (× 1).
    pub estimated: Option<Usd>,
    /// Priced router requests of the day.
    pub requests: u64,
    /// The bill of the day.
    pub billed: Option<Usd>,
    /// The day is compared: the router log covers all of it (it is after the
    /// day of the provider's first logged request), it has priced requests
    /// and none without a price, and the bill has a cost for it.
    pub compared: bool,
}

/// Billed vs estimated cost of one provider over the days both cover.
#[derive(Clone, Debug, PartialEq)]
pub struct Calibration {
    /// Profile (router member).
    pub profile: ProfileId,
    /// Its name.
    pub name: String,
    /// Billed cost of the compared days (`cost_usd` of the usage API).
    pub billed: Usd,
    /// Estimate of the compared days at list price (× 1).
    pub estimated: Usd,
    /// Priced router requests of the compared days.
    pub requests: u64,
    /// The ratio in effect now.
    pub current: Multiplier,
    /// Every day of the bill, oldest first.
    pub days: Vec<CalibrationDay>,
}

impl Calibration {
    /// What the comparison suggests.
    pub fn suggestion(&self) -> Suggestion {
        suggest(self.billed, self.estimated, self.requests)
    }

    /// The suggested ratio (`None` when there is no valid one).
    pub fn ratio(&self) -> Option<Multiplier> {
        match self.suggestion() {
            Suggestion::Ratio(r) => Some(r),
            _ => None,
        }
    }

    /// Number of compared days.
    pub fn compared_days(&self) -> usize {
        self.days.iter().filter(|d| d.compared).count()
    }
}

/// Compare the daily bill of `usage` with the router's `rows` of `profile`
/// over the same range, day by day. Only days the router log covers whole are
/// compared: a bill also counts usage that did not go through the router (the
/// days before it was installed, the hours of the day it was installed), so
/// the day of `first_logged` (the provider's first request in the log) and
/// earlier days are left out, as are days without a router request and days
/// with a request the price table cannot price.
#[allow(clippy::too_many_arguments)]
pub fn compare(
    profile: ProfileId,
    name: String,
    current: Multiplier,
    usage: &UsageReport,
    rows: &[RequestRow],
    first_logged: Option<Timestamp>,
    table: &PriceTable,
    settings: &PriceSettings,
) -> Calibration {
    let key = |t: Timestamp| {
        let (y, m, d) = t.utc_date();
        format!("{y:04}-{m:02}-{d:02}")
    };
    // Per day: (estimate, priced requests, requests with usage but no price).
    let mut local: BTreeMap<String, (Usd, u64, u64)> = BTreeMap::new();
    for row in rows {
        let e = local.entry(key(row.started_at)).or_default();
        match list_cost(row, &profile, table, settings) {
            Some(c) => {
                e.0 = e.0.saturating_add(c);
                e.1 += 1;
            }
            None if row.input_tokens.is_some() || row.output_tokens.is_some() => e.2 += 1,
            None => {}
        }
    }
    let covered_after = first_logged.map(|t| t.utc_day_start().as_millis());
    let days: Vec<CalibrationDay> = usage
        .daily
        .iter()
        .map(|d| {
            let day = key(d.start);
            let (est, requests, unpriced) = local.get(&day).copied().unwrap_or_default();
            let whole = covered_after.is_some_and(|f| d.start.utc_day_start().as_millis() > f);
            CalibrationDay {
                estimated: (requests > 0).then_some(est),
                requests,
                billed: d.cost,
                compared: whole && requests > 0 && unpriced == 0 && d.cost.is_some(),
                day,
            }
        })
        .collect();
    let compared = || days.iter().filter(|d| d.compared);
    let billed = compared()
        .filter_map(|d| d.billed)
        .fold(Usd::ZERO, Usd::saturating_add);
    let estimated = compared()
        .filter_map(|d| d.estimated)
        .fold(Usd::ZERO, Usd::saturating_add);
    let requests = compared().map(|d| d.requests).sum();
    Calibration {
        profile,
        name,
        billed,
        estimated,
        requests,
        current,
        days,
    }
}

/// Load billing (the provider's usage API; rate-limited, so only on request:
/// daily UTC buckets, the finest it has) and the router's requests of the same
/// days, and [`compare`] them at the price table in use.
pub async fn load_calibration(
    service: Arc<dyn SwitchService>,
    profile: ProfileId,
    name: String,
    current: Multiplier,
) -> Result<Calibration> {
    let report = service
        .account(AccountRequest {
            profile_id: Some(profile.clone()),
            line_id: None,
            usage: Some(UsageQuery::last_days(CALIBRATION_DAYS)),
        })
        .await?;
    let usage = match (report.usage, report.usage_error) {
        (Some(u), _) => u,
        (None, Some(e)) => return Err(e),
        (None, None) => return Err(Error::other("the provider sent no usage report")),
    };
    let table = service.price_table().await?;
    let settings = service.profile_set().await?.settings.router.stats.prices;
    let query =
        |from: Option<Timestamp>, to: Option<Timestamp>, descending: bool, limit| RequestQuery {
            from,
            to,
            member: Some(profile.clone()),
            source: Some(RequestSource::Router),
            limit,
            sort: RequestSort {
                key: RequestSortKey::Time,
                descending,
            },
            ..RequestQuery::default()
        };
    // The provider's first request in the log (any time).
    let first_logged = service
        .router_requests(query(None, None, false, 1))
        .await?
        .rows
        .first()
        .map(|r| r.started_at);
    // Every router request of the range, newest first, a page at a time.
    let mut rows: Vec<RequestRow> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut to = usage.end;
    for _ in 0..CALIBRATION_PAGES {
        let page = service
            .router_requests(query(
                Some(usage.start),
                Some(to),
                true,
                CALIBRATION_PAGE_ROWS,
            ))
            .await?;
        let before = rows.len();
        rows.extend(page.rows.into_iter().filter(|r| seen.insert(r.id)));
        let Some(oldest) = rows.iter().map(|r| r.started_at).min() else {
            break;
        };
        if !page.truncated || rows.len() == before {
            break;
        }
        // Rows of the oldest one's millisecond may continue on the next page;
        // the ids already read are skipped.
        to = Timestamp::from_millis(oldest.as_millis() + 1);
    }
    Ok(compare(
        profile,
        name,
        current,
        &usage,
        &rows,
        first_logged,
        &table,
        &settings,
    ))
}

/// Edits and reads of the price section.
#[derive(Debug, Default)]
pub struct Prices {
    /// Ratio being edited: (profile, text).
    pub editing: Option<(ProfileId, String)>,
    /// Feed state (price table origin).
    pub feeds: Loader<FeedsStatus>,
    /// Billing comparison being loaded / shown.
    pub calibration: Loader<Calibration>,
    /// The price table in use (`SwitchService::price_table`), for "View…".
    pub table: Loader<PriceTable>,
    /// Give the ratio field the keyboard focus when it appears (after 编辑).
    pub focus: bool,
}

/// The providers of the price list, router members first: every key-based
/// provider (the official login is billed by ChatGPT), whether the router is
/// on or not: (profile, name, usage API).
pub fn providers(cx: &Cx<'_>) -> Vec<(ProfileId, String, bool)> {
    let Some(set) = cx.data.profiles.value.as_ref() else {
        return Vec::new();
    };
    let members = &set.settings.router.members;
    let mut list: Vec<&superba_core::Profile> = set
        .profiles
        .iter()
        .filter(|p| {
            p.builtin != Some(superba_core::BuiltinProfile::Official)
                && cx
                    .data
                    .sites
                    .iter()
                    .find(|s| s.id == p.site_id)
                    .is_none_or(|s| s.kind != superba_core::SiteKind::Official)
        })
        .collect();
    list.sort_by_key(|p| {
        members
            .iter()
            .position(|m| m == &p.id)
            .unwrap_or(usize::MAX)
    });
    list.into_iter()
        .map(|p| {
            let site = cx.data.sites.iter().find(|s| s.id == p.site_id);
            let usage = site.is_some_and(|s| s.capabilities.usage_api);
            let name = if p.name.is_empty() {
                site.map(|s| cx.tr.text(&s.name))
                    .unwrap_or_else(|| p.id.to_string())
            } else {
                p.name.clone()
            };
            (p.id.clone(), name, usage)
        })
        .collect()
}

/// Start loading a billing comparison for `profile`.
pub fn start_calibration(cx: &Cx<'_>, state: &mut State, profile: ProfileId, name: String) {
    let current = ratio_of(&state.stats_settings(cx), &profile);
    let service = cx.service.clone();
    state.prefs.prices.calibration.reset();
    state
        .prefs
        .prices
        .calibration
        .start(async move { load_calibration(service, profile, name, current).await });
}

/// What is left of the price section on the Router page (user requirement
/// 115): a link to the Models page, where prices, ratios and calibration are.
pub fn moved_row(ui: &mut Ui, cx: &Cx<'_>, out: &mut Vec<Action>) {
    crate::pages::section(ui, cx, &cx.tr.t("prices.title"), None);
    let r = ui
        .add(Button::ghost(cx.tr.t("prices.moved")).small())
        .on_hover_text(cx.tr.t("prices.moved_tip"));
    if r.clicked() {
        out.push(Action::Go(crate::pages::Page::Models));
    }
}

/// Open the billing comparison started from the Usage page's cost view once
/// it has loaded (every frame of the Router and Usage pages).
pub fn poll_calibration(state: &mut State) {
    let p = &mut state.prefs.prices;
    if p.calibration.poll()
        && let Some(c) = p.calibration.value.clone()
    {
        state.dialog = Some(Dialog::Calibrate(c));
    }
}

/// A ratio that may be far outside the valid range, for the refusal text
/// (`350680000`, `0.00002`, `152.3`).
fn ratio_value_text(ratio: f64) -> String {
    if !ratio.is_finite() {
        return "∞".to_owned();
    }
    if ratio >= 1000.0 {
        return format!("{ratio:.0}");
    }
    let s = format!("{ratio:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "0" {
        format!("{ratio:e}")
    } else {
        s.to_owned()
    }
}

/// What a billing comparison says: the suggested ratio, or why there is none
/// (nothing comparable, too little data, or out of range).
pub fn suggestion_text(tr: &Tr, c: &Calibration) -> String {
    let money = |u: Usd| u.amount(2);
    let (min, max) = (PriceSettings::MIN_RATIO, PriceSettings::MAX_RATIO);
    match c.suggestion() {
        Suggestion::Ratio(r) => tr.f(
            "prices.calibrate_result",
            &[
                ("days", &c.compared_days()),
                ("billed", &money(c.billed)),
                ("est", &money(c.estimated)),
                ("n", &c.requests),
                ("ratio", &r),
            ],
        ),
        Suggestion::NoData => tr.t("prices.calibrate_no_data"),
        Suggestion::TooLittle => tr.f(
            "prices.calibrate_too_little",
            &[
                ("n", &c.requests),
                ("est", &money(c.estimated)),
                ("min_n", &MIN_CALIBRATION_REQUESTS),
                ("min_est", &money(MIN_CALIBRATION_ESTIMATE)),
            ],
        ),
        Suggestion::OutOfRange(ratio) => tr.f(
            "prices.calibrate_out_of_range",
            &[
                ("billed", &money(c.billed)),
                ("est", &money(c.estimated)),
                ("ratio", &ratio_value_text(ratio)),
                ("min", &min),
                ("max", &max),
            ],
        ),
    }
}

/// The warning under a provider whose stored ratio is out of range (ignored,
/// × 1 used), `None` for a valid or missing one.
pub fn ignored_ratio_text(
    tr: &Tr,
    stats: &RouterStatsSettings,
    profile: &ProfileId,
) -> Option<String> {
    let stored = *stats.prices.ratio_by_profile.get(profile)?;
    (!PriceSettings::is_valid_ratio(stored)).then(|| {
        tr.f(
            "prices.ratio_ignored",
            &[
                ("ratio", &stored),
                ("min", &PriceSettings::MIN_RATIO),
                ("max", &PriceSettings::MAX_RATIO),
            ],
        )
    })
}

/// Body of the calibration dialog.
pub fn calibrate_dialog(
    ui: &mut Ui,
    cx: &Cx<'_>,
    state: &mut State,
    c: &Calibration,
    close: &mut bool,
    out: &mut Vec<Action>,
) {
    let _ = out;
    ui.label(Text::title(
        cx.tr.f("prices.calibrate_title", &[("provider", &c.name)]),
        cx.pal,
    ));
    let ratio = c.ratio();
    dialog_body(ui, |ui| {
        let text = Text::small(suggestion_text(cx.tr, c), cx.pal);
        ui.add(
            egui::Label::new(if ratio.is_some() {
                text
            } else {
                text.color(cx.pal.red)
            })
            .wrap(),
        );
        let table = Table::new(&[1.0, 1.0, 1.0]).right_aligned(&[1, 2]);
        table.header(
            ui,
            &[
                cx.tr.t("prices.day"),
                cx.tr.t("prices.estimated"),
                cx.tr.t("prices.billed"),
            ],
        );
        let dollars =
            |u: Option<Usd>| u.map_or_else(|| "—".into(), |u| format!("${}", u.amount(2)));
        // Days left out of the comparison keep the muted text colour.
        for (i, d) in c.days.iter().enumerate() {
            table.row(ui, size::ROW, i + 1 == c.days.len(), |ui, col| {
                let text = Text::small(
                    match col {
                        0 => d.day.clone(),
                        1 => dollars(d.estimated),
                        _ => dollars(d.billed),
                    },
                    cx.pal,
                );
                ui.label(if d.compared {
                    text.color(cx.pal.text)
                } else {
                    text
                });
            });
        }
        ui.add_space(space::S);
        ui.add(egui::Label::new(Text::caption(cx.tr.t("prices.calibrate_window"), cx.pal)).wrap());
        ui.add(egui::Label::new(Text::caption(cx.tr.t("prices.calibrate_note"), cx.pal)).wrap());
    });
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(
                    Button::primary(cx.tr.t("prices.calibrate_apply"))
                        .small()
                        .enabled(ratio.is_some()),
                )
                .clicked()
                && let Some(r) = ratio
            {
                let next = with_ratio(&state.stats_settings(cx), &c.profile, r);
                state.save_stats(cx, next);
                *close = true;
            }
            if ui
                .add(Button::ghost(cx.tr.t("action.cancel")).small())
                .clicked()
            {
                *close = true;
            }
        });
    });
}

/// Open the price table dialog (loads the table in use the first time).
pub fn open_table(cx: &Cx<'_>, state: &mut State) {
    let t = &mut state.prefs.prices.table;
    if t.value.is_none() && !t.loading() {
        let service = cx.service.clone();
        t.start(async move { service.price_table().await });
    }
    state.dialog = Some(Dialog::Prices);
}

/// Rows of the price table dialog: model, input, cached input, output (USD per
/// 1M tokens) and the source page's host.
pub fn table_rows(table: &PriceTable) -> Vec<[String; 5]> {
    table
        .entries
        .iter()
        .map(|(model, e)| {
            let host = e
                .source
                .as_deref()
                .and_then(|u| url::Url::parse(u).ok())
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_else(|| "—".to_owned());
            [
                model.clone(),
                e.input.to_string(),
                e.cached_input.unwrap_or(e.input).to_string(),
                e.output.to_string(),
                host,
            ]
        })
        .collect()
}

/// The price table dialog body.
pub(super) fn table_dialog(ui: &mut Ui, cx: &Cx<'_>, state: &mut State, close: &mut bool) {
    let t = &mut state.prefs.prices.table;
    t.poll();
    ui.label(Text::title(cx.tr.t("prices.view_title"), cx.pal));
    dialog_body(ui, |ui| match (&t.value, &t.error) {
        (Some(table), _) if table.entries.is_empty() => {
            ui.add(egui::Label::new(Text::small(cx.tr.t("prices.view_empty"), cx.pal)).wrap());
        }
        (Some(table), _) => {
            ui.label(Text::small(
                cx.tr.f("prices.view_body", &[("rev", &table.rev)]),
                cx.pal,
            ));
            ui.add_space(space::S);
            let rows = table_rows(table);
            let headers = [
                "prices.col.model",
                "prices.col.input",
                "prices.col.cached",
                "prices.col.output",
                "prices.col.source",
            ];
            // The output column keeps the inset before the hosts on top of the
            // width the other prices get.
            let table = Table::new(&[1.6, 0.8, 0.8, 0.8, 1.0])
                .min_widths(&[0.0, 0.0, 0.0, Table::RIGHT_INSET, 0.0])
                .right_aligned(&[1, 2, 3]);
            table.header(ui, &headers.map(|h| cx.tr.t(h)));
            // The dialog's body scrolls the rows (its title and 关闭 stay).
            for (i, row) in rows.iter().enumerate() {
                table.row(ui, size::ROW, i + 1 == rows.len(), |ui, col| {
                    let text = Text::small(&row[col], cx.pal);
                    // Model ids are ids: monospace; prices and hosts are not.
                    ui.label(if col == 0 {
                        Text::mono(&row[col], cx.pal)
                    } else if col == 4 {
                        text
                    } else {
                        text.color(cx.pal.text)
                    });
                });
            }
        }
        (None, Some(e)) => {
            ui.label(Text::small(error_text(cx.tr, e), cx.pal));
        }
        _ => {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
            ui.label(Text::small(cx.tr.t("prices.view_loading"), cx.pal));
        }
    });
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(Button::ghost(cx.tr.t("action.close")).small())
                .clicked()
            {
                *close = true;
            }
        });
    });
}
