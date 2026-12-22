//! The "Stocks & currency" widget. Prices come from Yahoo Finance's chart address (works without
//! an account; unofficial, may be delayed or stop working). Opt-in: nothing is asked until the
//! person has added the widget and typed symbols. Only the symbols they chose are sent, nothing
//! about the person. All downloads go through `net` on the shared `Poller` thread (never the UI
//! thread), only while a widget shows, every 15/30/60 minutes (setting), the symbols one after the
//! other with a short pause, at most 10. After a failed round the next try waits longer.

use crate::i18n::{t, tf};
use crate::widgets::{look_settings, problem_line, text_scale, DeskWidget, Poller, Trouble, WidgetOutput};
use egui::{Color32, Pos2, Sense, Ui};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const MAX_SYMBOLS: usize = 10;

#[derive(Clone, Debug, PartialEq)]
pub struct Quote {
    pub symbol: String,
    pub name: String,
    pub price: f64,
    pub prev_close: Option<f64>,
    pub currency: String,
    /// Today's prices over the day (for the small graph); empty when the answer had none.
    pub spark: Vec<f32>,
}

#[derive(Default)]
struct State {
    quotes: HashMap<String, Quote>,
    /// The symbols the last round asked for, and the ones the widgets want now.
    fetched_for: Vec<String>,
    wanted: Vec<String>,
    /// When each symbol was last asked for by a widget on show (several widgets share the reader).
    asked: HashMap<String, Instant>,
    interval: Duration,
    next_due: Option<Instant>,
    fails: u32,
    /// The last round got nothing at all: since when, and when it is tried again.
    trouble: Option<Trouble>,
    updated: Option<chrono::DateTime<chrono::Local>>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static POLL: Poller = Poller::new();

/// Where a symbol's price is asked for.
fn chart_url(symbol: &str) -> String {
    format!("https://query1.finance.yahoo.com/v8/finance/chart/{}?range=1d&interval=15m", crate::net::url_encode(symbol))
}

// ---- Checking a symbol as it is added -----------------------------------------------------------

/// What the price service said about a new symbol.
#[derive(Clone, Debug, PartialEq)]
enum Checked {
    /// It exists; its name ("" when the service gives none).
    Found(String),
    NotFound,
    /// No connection, or an answer that says neither: added as it is, its price is read later.
    Unknown,
}

/// Reads the answer to a check. The service says "no such symbol" with an error status.
fn checked(answer: Result<Vec<u8>, crate::net::NetError>) -> Checked {
    match answer {
        Ok(body) => parse_chart(&String::from_utf8_lossy(&body)).map(|q| Checked::Found(q.name)).unwrap_or(Checked::Unknown),
        Err(crate::net::NetError::Status(_, _, 400 | 404 | 422)) => Checked::NotFound,
        Err(_) => Checked::Unknown,
    }
}

/// The symbol being added from a widget's settings (one at a time).
#[derive(Clone)]
struct Check {
    box_id: u64,
    symbol: String,
    name: String,
    asked: Instant,
    /// None while the answer is awaited.
    result: Option<Checked>,
}

static CHECK: Mutex<Option<Check>> = Mutex::new(None);

/// Asks about `symbol` once, on a helper thread. False when it couldn't be started.
fn start_check(box_id: u64, symbol: String, name: String) -> bool {
    let asked = Instant::now();
    let Ok(mut g) = CHECK.lock() else { return false };
    *g = Some(Check { box_id, symbol: symbol.clone(), name, asked, result: None });
    drop(g);
    std::thread::Builder::new()
        .name("quote-check".into())
        .spawn(move || {
            let result = std::panic::catch_unwind(|| checked(crate::net::fetch(&chart_url(&symbol), 200 * 1024, Duration::from_secs(20), false))).unwrap_or(Checked::Unknown);
            if let Ok(mut g) = CHECK.lock() {
                // (Not when another symbol has been asked about since.)
                if let Some(c) = g.as_mut().filter(|c| c.asked == asked) {
                    c.result = Some(result);
                }
            }
            #[cfg(windows)]
            crate::runloop::wake_after(Duration::ZERO);
        })
        .is_ok()
}

fn add_symbol(data: &mut Value, symbol: &str, name: &str) {
    let entry = json!({ "symbol": symbol, "name": name });
    match data.get_mut("symbols").and_then(|v| v.as_array_mut()) {
        Some(a) => a.push(entry),
        None => data["symbols"] = json!([entry]),
    }
}

/// A symbol as Yahoo wants it: letters, digits and . - ^ = only (stocks "SAN.MC", currencies
/// "EURUSD=X", indexes "^GSPC"); None for anything else.
pub fn clean_symbol(s: &str) -> Option<String> {
    let s = s.trim().to_uppercase();
    let ok = !s.is_empty() && s.chars().count() <= 20 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '^' | '='));
    ok.then_some(s)
}

/// The quote in a chart answer (`chart.result[0].meta`); None if it isn't one.
pub fn parse_chart(body: &str) -> Option<Quote> {
    let v: Value = serde_json::from_str(body).ok()?;
    let meta = v.get("chart")?.get("result")?.get(0)?.get("meta")?;
    let price = meta.get("regularMarketPrice")?.as_f64()?;
    let prev = meta.get("chartPreviousClose").and_then(|v| v.as_f64()).or_else(|| meta.get("previousClose").and_then(|v| v.as_f64()));
    let text = |k: &str| meta.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let name = [text("shortName"), text("longName")].into_iter().find(|n| !n.is_empty()).unwrap_or_default();
    let spark: Vec<f32> = v["chart"]["result"][0]["indicators"]["quote"][0]["close"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect())
        .unwrap_or_default();
    Some(Quote { symbol: text("symbol"), name, price, prev_close: prev.filter(|p| *p > 0.0), currency: text("currency"), spark })
}

/// The change since the previous close, in percent.
pub fn change_pct(price: f64, prev: Option<f64>) -> Option<f64> {
    prev.filter(|p| *p > 0.0).map(|p| (price - p) / p * 100.0)
}

/// Decimals for a price: 4 for currency pairs ("…=X"), 2 otherwise.
pub fn decimals(symbol: &str) -> usize {
    if symbol.to_uppercase().ends_with("=X") {
        4
    } else {
        2
    }
}

/// "+1.23 %" / "−0.40 %" (a real minus sign).
pub fn change_text(pct: f64) -> String {
    let r = (pct * 100.0).round() / 100.0;
    if r == 0.0 {
        "0.00 %".to_string()
    } else if r > 0.0 {
        format!("+{r:.2} %")
    } else {
        format!("\u{2212}{:.2} %", -r)
    }
}

fn price_text(q: &Quote, symbol: &str) -> String {
    let p = format!("{:.*}", decimals(symbol), q.price);
    if q.currency.is_empty() {
        p
    } else {
        format!("{p} {}", q.currency)
    }
}

/// One reading round (called by the poller thread about once a minute; it only does something
/// when a round is due).
fn job() {
    let (symbols, interval) = {
        let Ok(g) = STATE.lock() else { return };
        let Some(s) = g.as_ref() else { return };
        let due = s.next_due.map(|d| Instant::now() >= d).unwrap_or(true);
        if s.wanted.is_empty() || (!due && s.fetched_for == s.wanted) {
            return;
        }
        (s.wanted.clone(), s.interval)
    };
    let mut got: Vec<(String, Option<Quote>)> = Vec::new();
    let mut offline = true; // no symbol reached the server
    for (i, sym) in symbols.iter().enumerate() {
        if i > 0 {
            std::thread::sleep(Duration::from_secs(1));
        }
        let answer = crate::net::fetch(&chart_url(sym), 200 * 1024, Duration::from_secs(20), false);
        offline &= answer.as_ref().is_err_and(|e| e.offline());
        let q = answer.ok().and_then(|b| parse_chart(&String::from_utf8_lossy(&b)));
        got.push((sym.clone(), q));
    }
    let any = got.iter().any(|(_, q)| q.is_some());
    if let Ok(mut g) = STATE.lock() {
        if let Some(s) = g.as_mut() {
            for (sym, q) in got {
                if let Some(q) = q {
                    s.quotes.insert(sym, q);
                }
            }
            s.fetched_for = symbols;
            if any {
                s.fails = 0;
                s.trouble = None;
                s.updated = Some(chrono::Local::now());
                s.next_due = Some(Instant::now() + interval);
            } else {
                // Nothing came: try again after 2, 4, 8 ... minutes (at most the interval or an hour).
                s.fails = s.fails.saturating_add(1);
                let wait = Duration::from_secs(120u64.saturating_mul(1 << s.fails.min(5))).min(interval.max(Duration::from_secs(120))).min(Duration::from_secs(3600));
                s.next_due = Some(Instant::now() + wait);
                s.trouble = Some(Trouble::after(s.trouble, chrono::Local::now(), wait, offline));
            }
        }
    }
}

fn symbols_of(data: &Value) -> Vec<(String, String)> {
    data.get("symbols")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    let sym = clean_symbol(e.get("symbol")?.as_str()?)?;
                    Some((sym, e.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string()))
                })
                .take(MAX_SYMBOLS)
                .collect()
        })
        .unwrap_or_default()
}

fn interval_minutes(data: &Value) -> u64 {
    match data.get("interval").and_then(|v| v.as_u64()) {
        Some(30) => 30,
        Some(60) => 60,
        _ => 15,
    }
}

pub struct Quotes;

impl DeskWidget for Quotes {
    fn needs_setup(&self) -> bool {
        true
    }

    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let sc = text_scale(data);
        let syms = symbols_of(data);
        let show_pct = data.get("pct").and_then(|v| v.as_bool()).unwrap_or(true);
        let rect = ui.max_rect();
        let mut out = WidgetOutput { changed: false, repaint_after: Some(Duration::from_secs(60)) };
        if syms.is_empty() {
            out.repaint_after = None; // only the hint shows: nothing to redraw until the settings change
            ui.add_space(6.0);
            ui.label(egui::RichText::new(t("Right-click here and choose \"Widget settings…\" to add symbols.")).size(13.0 * sc).color(crate::ink::gray(220)));
            return out;
        }
        // Tell the helper what to read (it starts reading only now, while the widget shows).
        let (quotes, trouble, updated) = {
            let Ok(mut g) = STATE.lock() else { return out };
            let s = g.get_or_insert_with(Default::default);
            let now = Instant::now();
            for x in &syms {
                s.asked.insert(x.0.clone(), now);
            }
            // Every widget on show keeps its symbols; one not drawn for 3 minutes lets go of them.
            s.asked.retain(|_, t| now.duration_since(*t) < Duration::from_secs(180));
            let mut wanted: Vec<String> = s.asked.keys().cloned().collect();
            wanted.sort();
            s.wanted = wanted;
            s.interval = Duration::from_secs(interval_minutes(data) * 60);
            (s.quotes.clone(), s.trouble, s.updated)
        };
        POLL.ask("quotes", Duration::from_secs(60), job);
        // Still waiting for the first answer: look again soon, so the prices show as soon as they come.
        if quotes.is_empty() && trouble.is_none() {
            out.repaint_after = Some(Duration::from_secs(2));
        }
        let green = crate::ink::adapt(Color32::from_rgb(100, 210, 120));
        let red = crate::ink::adapt(Color32::from_rgb(240, 100, 95));
        let p = ui.painter_at(rect);
        let row_h = 24.0 * sc;
        let footer_h = 16.0 * sc;
        // Fixed columns, so every row lines up: change, price, graph (widths of the widest row).
        let width_of = |text: String, size: f32| p.layout_no_wrap(text, egui::FontId::proportional(size * sc), Color32::WHITE).size().x;
        let (mut w_pct, mut w_price) = (0.0_f32, 0.0_f32);
        for (sym, _) in &syms {
            if let Some(q) = quotes.get(sym) {
                if show_pct {
                    if let Some(pct) = change_pct(q.price, q.prev_close) {
                        w_pct = w_pct.max(width_of(change_text(pct), 12.5));
                    }
                }
                w_price = w_price.max(width_of(price_text(q, sym), 13.5));
            }
        }
        let tri_w = if w_pct > 0.0 { 18.0 } else { 0.0 };
        let right_pct = rect.max.x - 6.0;
        let right_price = right_pct - w_pct - tri_w;
        let gw = 44.0 * sc;
        let right_graph = right_price - w_price - 10.0;
        let mut y = rect.min.y + 2.0;
        for (sym, label) in &syms {
            if y + row_h + footer_h > rect.max.y + 1.0 {
                break;
            }
            let row = egui::Rect::from_min_size(Pos2::new(rect.min.x, y), egui::vec2(rect.width(), row_h));
            y += row_h;
            let q = quotes.get(sym);
            let dim = trouble.is_some();
            let text_col = if dim { crate::ink::faint() } else { crate::ink::text() };
            let cy = row.center().y;
            let mut name_right = right_price - w_price - 10.0;
            if let Some(q) = q {
                let mut trend = None;
                if show_pct {
                    if let Some(pct) = change_pct(q.price, q.prev_close) {
                        let col = if dim { crate::ink::faint() } else if pct >= 0.0 { green } else { red };
                        trend = Some(col);
                        p.text(Pos2::new(right_pct, cy), egui::Align2::RIGHT_CENTER, change_text(pct), egui::FontId::proportional(12.5 * sc), col);
                        // A small triangle in its own column: up for a rise, down for a fall.
                        let (tx, s) = (right_pct - w_pct - 8.0, 3.5 * sc);
                        let tri = if pct >= 0.0 { [Pos2::new(tx, cy - s), Pos2::new(tx + s, cy + s * 0.8), Pos2::new(tx - s, cy + s * 0.8)] } else { [Pos2::new(tx, cy + s), Pos2::new(tx + s, cy - s * 0.8), Pos2::new(tx - s, cy - s * 0.8)] };
                        p.add(egui::Shape::convex_polygon(tri.to_vec(), col, egui::Stroke::NONE));
                    }
                }
                p.text(Pos2::new(right_price, cy), egui::Align2::RIGHT_CENTER, price_text(q, sym), egui::FontId::proportional(13.5 * sc), text_col);
                // The day's graph: the same column in every row, when the name still has room.
                if right_graph - gw - row.min.x > 70.0 * sc {
                    if !dim && q.spark.len() > 1 {
                        let (lo, hi) = q.spark.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
                        let span = (hi - lo).max(f32::EPSILON);
                        let vals: Vec<f32> = q.spark.iter().map(|v| (v - lo) / span).collect();
                        let gr = egui::Rect::from_min_size(Pos2::new(right_graph - gw, cy - 8.0 * sc), egui::vec2(gw, 16.0 * sc));
                        crate::widgets::sparkline(&p.with_clip_rect(gr), gr, &vals, vals.len(), trend.unwrap_or(crate::ink::soft()));
                    }
                    name_right = right_graph - gw - 10.0;
                }
            } else {
                p.text(Pos2::new(right_price, cy), egui::Align2::RIGHT_CENTER, "–", egui::FontId::proportional(13.5 * sc), crate::ink::faint());
            }
            let name = if !label.is_empty() {
                label.clone()
            } else {
                q.map(|q| q.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| sym.clone())
            };
            let mut job = egui::text::LayoutJob::simple_singleline(name, egui::FontId::proportional(13.5 * sc), text_col);
            job.wrap.max_width = (name_right - row.min.x - 8.0).max(20.0);
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            job.wrap.overflow_character = Some('…');
            let g = p.layout_job(job);
            p.galley(Pos2::new(row.min.x + 6.0, cy - g.size().y / 2.0), g, text_col);
        }
        let foot = Pos2::new(rect.min.x + 6.0, (y + 4.0).min(rect.max.y - footer_h / 2.0));
        if let Some(tr) = &trouble {
            let strip = egui::Rect::from_min_max(foot - egui::vec2(0.0, 2.0), Pos2::new(rect.max.x - 6.0, foot.y + footer_h));
            let what = if tr.offline { t("No connection") } else { t("Prices not updated") };
            problem_line(&mut ui.new_child(egui::UiBuilder::new().max_rect(strip)), what, tr, sc, "");
        } else {
            let footer = if let Some(u) = updated { tf("updated {}", &[&crate::regional::time(&u)]) } else { t("Loading prices…").to_string() };
            p.text(foot, egui::Align2::LEFT_TOP, footer, egui::FontId::proportional(11.0 * sc), crate::ink::faint());
        }
        ui.allocate_rect(rect, Sense::hover());
        out
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = false;
        ui.label(egui::RichText::new(t("Symbols (stocks like MSFT or SAN.MC, currencies like EURUSD=X, indexes like ^GSPC)")).strong());
        let mut remove: Option<usize> = None;
        let syms = symbols_of(data);
        let list_id = ui.make_persistent_id("quotes-symbols");
        let moved = crate::reorder::rows(ui, list_id, syms.len(), |ui, i| {
            let (sym, name) = &syms[i];
            if ui.small_button(t("Remove")).clicked() {
                remove = Some(i);
            }
            ui.label(if name.is_empty() { sym.clone() } else { format!("{name}  ({sym})") });
        });
        changed |= crate::reorder::apply(data, "symbols", moved);
        if let Some(i) = remove {
            if let Some(arr) = data.get_mut("symbols").and_then(|v| v.as_array_mut()) {
                if i < arr.len() {
                    arr.remove(i);
                    changed = true;
                }
            }
        }
        // The answer about a symbol added from this box. An old one (the window was closed before it
        // came) is forgotten.
        let bid = crate::widgets::current_box(ui.ctx());
        let mut waiting = CHECK.lock().ok().and_then(|g| g.clone()).filter(|c| c.box_id == bid);
        let mut done = false;
        if let Some(c) = &waiting {
            if c.asked.elapsed() > Duration::from_secs(120) {
                done = true;
            } else {
                match &c.result {
                    Some(Checked::Found(found)) => {
                        let name = if c.name.is_empty() { found.chars().take(40).collect() } else { c.name.clone() };
                        add_symbol(data, &c.symbol, &name);
                        (changed, done) = (true, true);
                    }
                    Some(Checked::Unknown) => {
                        add_symbol(data, &c.symbol, &c.name);
                        (changed, done) = (true, true);
                    }
                    Some(Checked::NotFound) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(tf("\"{}\" was not found.", &[&c.symbol])).color(crate::theme::warn()));
                            if ui.button(t("Add anyway")).clicked() {
                                add_symbol(data, &c.symbol, &c.name);
                                (changed, done) = (true, true);
                            }
                            if ui.button(t("Cancel")).clicked() {
                                done = true;
                            }
                        });
                    }
                    None => {
                        ui.label(egui::RichText::new(tf("Checking {}…", &[&c.symbol])).weak());
                    }
                }
            }
        }
        if done {
            if let Ok(mut g) = CHECK.lock() {
                *g = None;
            }
            waiting = None;
        }
        let count = symbols_of(data).len();
        if count < MAX_SYMBOLS {
            let sid = ui.make_persistent_id("quotes-add");
            let mut sym: String = ui.ctx().data(|d| d.get_temp(sid)).unwrap_or_default();
            let mut name: String = ui.ctx().data(|d| d.get_temp(sid.with("name"))).unwrap_or_default();
            let checking = waiting.as_ref().is_some_and(|c| c.result.is_none());
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut sym).hint_text(t("Symbol")).desired_width(110.0));
                ui.add(egui::TextEdit::singleline(&mut name).hint_text(t("Name (optional)")).desired_width(150.0));
                name.truncate(name.char_indices().nth(24).map(|x| x.0).unwrap_or(name.len()));
                if ui.add_enabled(!checking && clean_symbol(&sym).is_some(), egui::Button::new(t("Add"))).clicked() {
                    if let Some(s) = clean_symbol(&sym) {
                        if !start_check(bid, s.clone(), name.trim().to_string()) {
                            add_symbol(data, &s, name.trim());
                            changed = true;
                        }
                        sym.clear();
                        name.clear();
                    }
                }
            });
            ui.ctx().data_mut(|d| {
                d.insert_temp(sid, sym);
                d.insert_temp(sid.with("name"), name);
            });
        }
        ui.add_space(6.0);
        let mut pct = data.get("pct").and_then(|v| v.as_bool()).unwrap_or(true);
        if ui.checkbox(&mut pct, t("Show change in %")).changed() {
            data["pct"] = json!(pct);
            changed = true;
        }
        ui.separator();
        changed |= look_settings(ui, data, false);
        ui.separator();
        let cur = interval_minutes(data);
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Update prices every"));
            for m in [15u64, 30, 60] {
                if ui.selectable_label(cur == m, tf("{} min", &[&m])).clicked() && cur != m {
                    data["interval"] = json!(m);
                    changed = true;
                }
            }
        });
        ui.label(egui::RichText::new(t("Prices come from Yahoo Finance (unofficial, may be delayed or stop working). For information only.")).weak());
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"chart":{"result":[{"meta":{"currency":"USD","symbol":"EURUSD=X","regularMarketPrice":1.0832,"regularMarketTime":1796417129,"longName":"EUR/USD","shortName":"EUR/USD","chartPreviousClose":1.0821}}],"error":null}}"#;

    #[test]
    fn parses_a_chart_answer() {
        let q = parse_chart(SAMPLE).unwrap();
        assert_eq!(q.symbol, "EURUSD=X");
        assert_eq!(q.name, "EUR/USD");
        assert_eq!(q.currency, "USD");
        assert!((q.price - 1.0832).abs() < 1e-9);
        assert_eq!(q.prev_close, Some(1.0821));
        // previousClose is used when chartPreviousClose is missing.
        let q = parse_chart(r#"{"chart":{"result":[{"meta":{"regularMarketPrice":10.0,"previousClose":8.0}}]}}"#).unwrap();
        assert_eq!(q.prev_close, Some(8.0));
        assert!(parse_chart(r#"{"chart":{"result":null,"error":{"code":"Not Found"}}}"#).is_none());
        assert!(parse_chart("not json").is_none());
    }

    #[test]
    fn a_new_symbol_is_found_missing_or_left_for_later() {
        use crate::net::NetError;
        assert_eq!(checked(Ok(SAMPLE.as_bytes().to_vec())), Checked::Found("EUR/USD".into()));
        assert_eq!(checked(Err(NetError::Status("h".into(), "/".into(), 404))), Checked::NotFound);
        assert_eq!(checked(Err(NetError::Status("h".into(), "/".into(), 429))), Checked::Unknown);
        assert_eq!(checked(Err(NetError::Connect("h".into()))), Checked::Unknown);
        assert_eq!(checked(Ok(b"<html>".to_vec())), Checked::Unknown);
    }

    #[test]
    fn reads_the_day_graph() {
        let q = parse_chart(r#"{"chart":{"result":[{"meta":{"regularMarketPrice":2.0},"indicators":{"quote":[{"close":[1.0,null,1.5,2.0]}]}}]}}"#).unwrap();
        assert_eq!(q.spark, vec![1.0, 1.5, 2.0]);
        assert!(parse_chart(SAMPLE).unwrap().spark.is_empty());
    }

    #[test]
    fn change_and_decimals() {
        assert_eq!(decimals("EURUSD=X"), 4);
        assert_eq!(decimals("MSFT"), 2);
        let pct = change_pct(110.0, Some(100.0)).unwrap();
        assert_eq!(change_text(pct), "+10.00 %");
        assert_eq!(change_text(change_pct(99.6, Some(100.0)).unwrap()), "\u{2212}0.40 %");
        assert_eq!(change_text(0.0), "0.00 %");
        assert!(change_pct(1.0, None).is_none());
        assert!(change_pct(1.0, Some(0.0)).is_none());
    }

    #[test]
    fn symbols_are_cleaned() {
        assert_eq!(clean_symbol(" san.mc "), Some("SAN.MC".to_string()));
        assert_eq!(clean_symbol("^gspc"), Some("^GSPC".to_string()));
        assert_eq!(clean_symbol("EURUSD=X"), Some("EURUSD=X".to_string()));
        assert!(clean_symbol("a/b").is_none());
        assert!(clean_symbol("").is_none());
        assert!(clean_symbol("A B").is_none());
    }
}
