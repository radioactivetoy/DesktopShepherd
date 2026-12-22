//! The Sticky note widget.

use super::*;
use std::ops::Range;

pub(super) struct Note;

/// How a line of a note starts.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Mark {
    Plain,
    /// "- " or "* "
    Bullet,
    /// "[ ]" or "[x]" (true = ticked)
    Tick(bool),
}

/// One line of a note, without its marks: what is shown, as places (bytes) in the saved text.
struct Line {
    mark: Mark,
    /// The line in the saved text, marks included.
    all: Range<usize>,
    /// What is between the brackets of a tick box (empty for other lines).
    tick: Range<usize>,
    /// The shown pieces, in order, and whether each is bold.
    runs: Vec<(Range<usize>, bool)>,
}

/// The brackets of a tick box at the start of `line`: what is in them (nothing, spaces or an x),
/// whether that ticks it, and where the text after them starts. Any other words in brackets are
/// just text.
fn tick_box(line: &str) -> Option<(Range<usize>, bool, usize)> {
    let end = line.strip_prefix('[')?.find(']')? + 1;
    let ticked = match line[1..end].trim() {
        "" => false,
        "x" | "X" => true,
        _ => return None,
    };
    let after = end + 1;
    Some((1..end, ticked, after + usize::from(line[after..].starts_with(' '))))
}

/// The marks are typed into the saved text (older versions show them as they are): a line starting
/// "- " or "* ", or "[ ]" or "[x]" (also "[]" and "[X]"), and **bold** within a line.
fn parse(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut start = 0;
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let (mark, tick, skip) = if line.starts_with("- ") || line.starts_with("* ") {
            (Mark::Bullet, 0..0, 2)
        } else if let Some((tick, ticked, skip)) = tick_box(line) {
            (Mark::Tick(ticked), tick.start + start..tick.end + start, skip)
        } else {
            (Mark::Plain, 0..0, 0)
        };
        let base = start + skip;
        let runs = bold_runs(&line[skip..]).into_iter().map(|(r, bold)| (r.start + base..r.end + base, bold)).collect();
        lines.push(Line { mark, all: start..start + line.len(), tick, runs });
        start += raw.len() + 1;
    }
    lines
}

/// Splits a line at its **bold** pieces (the stars are left out). The stars must touch the words
/// they make bold, so "2 ** 3" stays as typed, as does a "**" that is never closed.
fn bold_runs(line: &str) -> Vec<(Range<usize>, bool)> {
    let mut runs = Vec::new();
    let (mut done, mut from) = (0, 0);
    while let Some(open) = line[from..].find("**").map(|i| from + i) {
        let inner = open + 2;
        let first = line[inner..].chars().next();
        let close = first.filter(|c| !c.is_whitespace() && *c != '*').and_then(|c| {
            let after = inner + c.len_utf8();
            line[after..].match_indices("**").map(|m| after + m.0).find(|&end| !line[..end].ends_with(char::is_whitespace))
        });
        match close {
            Some(end) => {
                if open > done {
                    runs.push((done..open, false));
                }
                runs.push((inner..end, true));
                done = end + 2;
                from = done;
            }
            None => from = open + 1,
        }
    }
    if line.len() > done {
        runs.push((done..line.len(), false));
    }
    runs
}

fn has_marks(lines: &[Line]) -> bool {
    lines.iter().any(|l| l.mark != Mark::Plain || l.runs.iter().any(|r| r.1))
}

/// Where in the saved text (in characters) the cursor goes for a click before the `shown`-th shown
/// character of `line`; past the end of the line: its end.
fn cursor_at(text: &str, line: &Line, shown: usize) -> usize {
    let mut left = shown;
    let mut at = line.all.end;
    for (r, _) in &line.runs {
        let n = text[r.clone()].chars().count();
        if left < n {
            at = r.start + text[r.clone()].char_indices().nth(left).map(|c| c.0).unwrap_or(0);
            break;
        }
        left -= n;
    }
    text[..at].chars().count()
}

/// Ticks or unticks the tick box of line `line`.
fn toggle_tick(text: &mut String, line: usize) -> bool {
    let lines = parse(text);
    let Some(l) = lines.get(line) else { return false };
    let Mark::Tick(ticked) = l.mark else { return false };
    text.replace_range(l.tick.clone(), if ticked { " " } else { "x" });
    true
}

/// The note drawn formatted (when it is not being typed in). Returns what was clicked: a tick box
/// (its line) or elsewhere (where the cursor goes).
enum Clicked {
    Tick(usize),
    Text(usize),
}

fn formatted(ui: &mut Ui, text: &str, lines: &[Line], size: f32, area: egui::Vec2) -> Option<Clicked> {
    let font = egui::FontId::proportional(size);
    let row = ui.fonts(|f| f.row_height(&font));
    let indent = |m: Mark| match m {
        Mark::Plain => 0.0,
        Mark::Bullet => size,
        Mark::Tick(_) => size * 1.5,
    };
    // Each line laid out, with its bold pieces again on their own (drawn a hair to the right over the
    // first, which makes them bold: no bold font is loaded).
    let laid: Vec<_> = lines
        .iter()
        .map(|l| {
            let wrap = (area.x - 24.0 - indent(l.mark)).max(20.0);
            let ticked = l.mark == Mark::Tick(true);
            let normal = if ticked { crate::ink::soft() } else { crate::ink::gray(235) };
            let strong = if ticked { crate::ink::soft() } else { crate::ink::strong() };
            let job = |only_bold: bool| {
                let mut job = egui::text::LayoutJob::default();
                job.wrap.max_width = wrap;
                for (r, bold) in &l.runs {
                    let color = match (bold, only_bold) {
                        (true, _) => strong,
                        (false, false) => normal,
                        (false, true) => Color32::TRANSPARENT,
                    };
                    let mut format = egui::TextFormat { font_id: font.clone(), color, ..Default::default() };
                    if ticked && color != Color32::TRANSPARENT {
                        format.strikethrough = Stroke::new(1.0_f32, color);
                    }
                    job.append(&text[r.clone()], 0.0, format);
                }
                job
            };
            let galley = ui.fonts(|f| f.layout_job(job(false)));
            let bold = l.runs.iter().any(|r| r.1).then(|| ui.fonts(|f| f.layout_job(job(true))));
            let height = galley.size().y.max(row);
            (galley, bold, height)
        })
        .collect();
    let total: f32 = laid.iter().map(|l| l.2).sum::<f32>() + 16.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(area.x, total.max(area.y)), Sense::click());
    let pointer = resp.hover_pos();
    let click = resp.clicked().then(|| resp.interact_pointer_pos()).flatten();
    let mut out = None;
    let mut y = rect.top() + 8.0;
    let mut over_tick = false;
    for (i, (l, (galley, bold, height))) in lines.iter().zip(laid).enumerate() {
        let x = rect.left() + 12.0;
        let tp = Pos2::new(x + indent(l.mark), y);
        match l.mark {
            Mark::Plain => {}
            Mark::Bullet => {
                ui.painter().circle_filled(Pos2::new(x + size * 0.35, y + row / 2.0), size * 0.15, crate::ink::gray(235));
            }
            Mark::Tick(ticked) => {
                let b = egui::Rect::from_center_size(Pos2::new(x + size * 0.5, y + row / 2.0), egui::Vec2::splat(size * 0.9));
                let hit = b.expand(3.0);
                let hovered = pointer.map(|p| hit.contains(p)).unwrap_or(false);
                over_tick |= hovered;
                let col = if hovered { crate::ink::strong() } else { crate::ink::soft() };
                let p = ui.painter();
                p.rect_stroke(b, 3.0, Stroke::new(1.3_f32, col), egui::StrokeKind::Inside);
                if ticked {
                    let c = b.center();
                    let k = size / 14.0;
                    let st = Stroke::new(1.8_f32, col);
                    p.line_segment([c + egui::vec2(-3.6, 0.2) * k, c + egui::vec2(-1.0, 2.9) * k], st);
                    p.line_segment([c + egui::vec2(-1.0, 2.9) * k, c + egui::vec2(3.8, -2.8) * k], st);
                }
                if click.map(|p| hit.contains(p)).unwrap_or(false) {
                    out = Some(Clicked::Tick(i));
                }
            }
        }
        if let Some(p) = click.filter(|p| out.is_none() && p.y >= y && p.y < y + height) {
            let shown = galley.cursor_from_pos(p - tp).ccursor.index;
            out = Some(Clicked::Text(cursor_at(text, l, shown)));
        }
        ui.painter().galley(tp, galley, Color32::WHITE);
        if let Some(b) = bold {
            ui.painter().galley(tp + egui::vec2(0.6, 0.0), b, Color32::WHITE);
        }
        y += height;
    }
    if pointer.is_some() {
        ui.ctx().set_cursor_icon(if over_tick { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Text });
    }
    // Below the last line (or above the first): the end of the note.
    if out.is_none() && click.is_some() {
        out = Some(Clicked::Text(text.chars().count()));
    }
    out
}

impl DeskWidget for Note {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let mut text = data.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let sc = text_scale(data);
        // Paper look: a stripe on the left edge and a small folded corner. By default they are the box's
        // own shade (soft white, or the wallpaper's shade when the box takes it); an accent chosen in
        // the widget settings colours them and adds a faint tint. It can be switched off.
        let full = ui.max_rect();
        if data_bool(data, "paper", true) {
            let custom = has_accent(data).then(|| widget_accent(data, Color32::WHITE));
            let p = ui.painter();
            let [r, g, b] = custom.map(|c| [c.r(), c.g(), c.b()]).unwrap_or([255, 255, 255]);
            let tone = |a: u8| Color32::from_rgba_unmultiplied(r, g, b, a);
            if custom.is_some() {
                p.rect_filled(full, 6.0, tone(10));
            }
            p.rect_filled(egui::Rect::from_min_max(full.min + egui::vec2(0.0, 6.0), Pos2::new(full.min.x + 3.0, full.max.y - 6.0)), 1.5, tone(if custom.is_some() { 170 } else { 45 }));
            let f = 12.0;
            let (a, b2) = (Pos2::new(full.max.x - f, full.max.y), Pos2::new(full.max.x, full.max.y - f));
            p.add(egui::Shape::convex_polygon(vec![a, b2, full.max], tone(if custom.is_some() { 90 } else { 30 }), Stroke::NONE));
        }
        // A long note scrolls (the wheel, and the cursor stays in view while typing); the bar only
        // shows when it doesn't fit. All ids are per box: every box's widget has the same egui ids.
        let bid = current_box(ui.ctx());
        let area = ui.available_size();
        let size = egui::TextStyle::Body.resolve(ui.style()).size * sc;
        let tid = egui::Id::new(("note-text", bid));
        let sid = egui::Id::new(("note-editing", bid));
        // While the note is typed in: (the field still has to take the keyboard, the box's window has
        // had it). Temporary, never saved.
        let mut editing: Option<(bool, bool)> = ui.ctx().data(|d| d.get_temp(sid));
        let formatting = data_bool(data, "formatting", true);
        // Formatted when it has marks and isn't being typed in; otherwise the text as it is.
        let lines = if formatting && editing.is_none() && !ui.memory(|m| m.has_focus(tid)) { parse(&text) } else { Vec::new() };
        let view = has_marks(&lines);
        let mut ticked = false;
        let typed = egui::ScrollArea::vertical()
            .id_salt(("note-scroll", bid))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if view {
                    match formatted(ui, &text, &lines, size, area) {
                        Some(Clicked::Tick(line)) => ticked = toggle_tick(&mut text, line),
                        Some(Clicked::Text(at)) => {
                            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), tid).unwrap_or_default();
                            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at))));
                            state.store(ui.ctx(), tid);
                            editing = Some((true, false));
                            ui.ctx().request_repaint();
                        }
                        None => {}
                    }
                    return false;
                }
                let r = ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .id(tid)
                        .hint_text(t("Type a note…"))
                        .frame(false)
                        .margin(egui::Margin::symmetric(12, 8))
                        .desired_width(f32::INFINITY)
                        .desired_rows(1)
                        .min_size(area)
                        .font(egui::FontId::proportional(size))
                        .text_color(crate::ink::gray(235)),
                );
                let front = ui.input(|i| i.viewport().focused.unwrap_or(false));
                // (Not `r.has_focus()`: that is already false once the window is no longer in front,
                // while the field keeps the keyboard inside the box until it is told to let go.)
                let typing = ui.memory(|m| m.has_focus(tid));
                // Back to the formatted look once typing is over (Esc, a click elsewhere in the box or
                // outside it).
                let marked = || formatting && has_marks(&parse(&text));
                if editing.map(|e| e.0).unwrap_or(false) {
                    r.request_focus();
                    editing = Some((false, false));
                    ui.ctx().request_repaint();
                } else if typing {
                    let had = editing.map(|e| e.1).unwrap_or(false);
                    if had && !front && marked() {
                        r.surrender_focus();
                        editing = None;
                        ui.ctx().request_repaint();
                    } else {
                        editing = Some((false, had || front));
                    }
                } else {
                    editing = None;
                    if marked() {
                        ui.ctx().request_repaint();
                    }
                }
                r.changed()
            })
            .inner;
        ui.ctx().data_mut(|d| match editing {
            Some(e) => d.insert_temp(sid, e),
            None => d.remove::<(bool, bool)>(sid),
        });
        let mut out = WidgetOutput::default();
        if typed || ticked {
            data["text"] = json!(text);
            out.changed = true;
        }
        out
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = false;
        let mut formatting = data_bool(data, "formatting", true);
        if ui.checkbox(&mut formatting, t("Formatting: bold, bullets and tick boxes")).changed() {
            data["formatting"] = json!(formatting);
            changed = true;
        }
        ui.label(egui::RichText::new(t("Type **bold**, start a line with \"- \" for a bullet, or with \"[ ] \" and then the text for a tick box: \"[ ] Buy milk\" (\"[x]\" is ticked). The marks show while you type.")).weak());
        ui.separator();
        changed |= look_settings(ui, data, false);
        let mut paper = data_bool(data, "paper", true);
        if ui.checkbox(&mut paper, t("Edge stripe and folded corner")).changed() {
            data["paper"] = json!(paper);
            changed = true;
        }
        changed
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    /// The shown text of each line with bold pieces in <>.
    fn shown(text: &str) -> Vec<(Mark, String)> {
        parse(text).iter().map(|l| (l.mark, l.runs.iter().map(|(r, b)| if *b { format!("<{}>", &text[r.clone()]) } else { text[r.clone()].to_string() }).collect())).collect()
    }

    #[test]
    fn marks_at_the_start_of_a_line_and_bold() {
        let p = |s: &str| (Mark::Plain, s.to_string());
        assert_eq!(shown(""), [p("")]);
        assert_eq!(shown("- a\n[ ] b\n[x] c"), [(Mark::Bullet, "a".into()), (Mark::Tick(false), "b".into()), (Mark::Tick(true), "c".into())]);
        assert_eq!(shown("* a\n[X] c\n[] d\n[x]e\n[ ]"), [(Mark::Bullet, "a".into()), (Mark::Tick(true), "c".into()), (Mark::Tick(false), "d".into()), (Mark::Tick(true), "e".into()), (Mark::Tick(false), "".into())]);
        assert_eq!(shown("-a\n [ ] b\n[milk]\n[ milk ] d\n[\n**a** b"), [p("-a"), p(" [ ] b"), p("[milk]"), p("[ milk ] d"), p("["), p("<a> b")]);
        assert_eq!(shown("**a** and **b c**"), [p("<a> and <b c>")]);
        assert_eq!(shown("**open\nclose**"), [p("**open"), p("close**")]);
        assert_eq!(shown("2 ** 3 ** 4 **** ** a**"), [p("2 ** 3 ** 4 **** ** a**")]);
        assert_eq!(shown("**a **b** c**"), [p("<a **b> c**")]);
        assert_eq!(shown("- **Ärger 😀** ö"), [(Mark::Bullet, "<Ärger 😀> ö".into())]);
        assert!(!has_marks(&parse("plain ** text")));
        assert!(has_marks(&parse("x\n**y**")));
    }

    #[test]
    fn a_click_finds_its_place_in_the_saved_text() {
        let text = "é\n- **ö😀** z";
        let lines = parse(text);
        assert_eq!(cursor_at(text, &lines[1], 0), 6);
        assert_eq!(cursor_at(text, &lines[1], 1), 7);
        assert_eq!(cursor_at(text, &lines[1], 3), 11);
        assert_eq!(cursor_at(text, &lines[1], 99), text.chars().count());
    }

    #[test]
    fn ticking_changes_only_the_box() {
        let mut text = "ü\r\n[ ] a\n[x] b".to_string();
        assert!(toggle_tick(&mut text, 1));
        assert!(toggle_tick(&mut text, 2));
        assert_eq!(text, "ü\r\n[x] a\n[ ] b");
        // However it was typed.
        let mut short = "[]é\n[X] b".to_string();
        assert!(toggle_tick(&mut short, 0));
        assert!(toggle_tick(&mut short, 1));
        assert_eq!(short, "[x]é\n[ ] b");
        assert!(!toggle_tick(&mut text, 0));
        assert!(!toggle_tick(&mut text, 9));
    }
}
