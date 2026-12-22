use super::*;

impl DeskApp {
    /// Whether "Undo" is for removed tasks (true) or a deleted box (false), and how long ago that
    /// was: whichever happened last. None when neither did in the last 8 seconds.
    #[cfg(windows)]
    fn last_removal(&self) -> Option<(bool, Duration)> {
        let tasks = self.removed_tasks.last().map(|r| r.2.elapsed());
        let boxes = self.deleted.last().map(|d| d.1.elapsed());
        newest_removal(tasks, boxes, Duration::from_secs(8))
    }

    /// A small note at the bottom of the main monitor after a box was deleted or tasks were taken
    /// off a To-do list, with "Undo".
    #[cfg(windows)]
    pub(super) fn show_undo_toast(&mut self, ctx: &egui::Context) {
        let Some((of_tasks, age)) = self.last_removal() else { return };
        let message = if of_tasks {
            match self.removed_tasks.last().map(|r| r.1.as_slice()) {
                Some([(_, task)]) => tf("“{}” deleted", &[&task["t"].as_str().unwrap_or("")]),
                Some(tasks) => tf("{} tasks deleted", &[&tasks.len()]),
                None => return,
            }
        } else {
            match self.deleted.last() {
                Some((f, _)) => tf("“{}” deleted", &[&f.name]),
                None => return,
            }
        };
        let left = Duration::from_secs(8).saturating_sub(age);
        let scale = desktop::system_scale();
        let work = desktop::work_area_at(Pos2::new(10.0, 10.0), scale);
        let (w, h) = (380.0_f32, 52.0_f32);
        let (x, y) = (work.center().x - w / 2.0, work.max.y - h - 24.0);
        let rect_px = [(x * scale) as i32, (y * scale) as i32, (w * scale) as i32, (h * scale) as i32];
        let force = self.panel_force;
        let mut undo = false;
        if let Some(mut hosts) = self.hosts.take() {
            hosts.panel(UNDO_PANEL, crate::host::PanelKind::Menu, "DesktopShepherd undo", rect_px, true, force, |pctx| {
                let frame = egui::Frame::new().fill(crate::theme::menu()).stroke(egui::Stroke::new(1.0_f32, crate::theme::line())).inner_margin(egui::Margin::symmetric(14, 10));
                egui::CentralPanel::default().frame(frame).show(pctx, |ui| {
                    // (The button first: a long name is cut, never the button.)
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(egui::RichText::new(t("Undo")).size(14.0)).clicked() {
                            undo = true;
                        }
                        ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                            ui.add(egui::Label::new(egui::RichText::new(&message).size(14.0).color(crate::theme::strong())).truncate());
                        });
                    });
                });
            });
            self.hosts = Some(hosts);
        }
        if undo && of_tasks {
            self.undo_removed_tasks();
            crate::runloop::wake_after(Duration::ZERO);
        } else if undo {
            if let Some((f, _)) = self.deleted.last() {
                self.actions.push(Act::RestoreDeleted(f.id));
            }
        }
        // Close it on time.
        ctx.request_repaint_after(left + Duration::from_millis(50));
        crate::runloop::wake_after(left + Duration::from_millis(50));
    }

    /// A small note at the bottom right of the main monitor: a new version is available.
    #[cfg(windows)]
    pub(super) fn show_update_toast(&mut self, rel: crate::update::Release) {
        let scale = desktop::system_scale();
        let work = desktop::work_area_at(Pos2::new(10.0, 10.0), scale);
        let (w, h) = (420.0_f32, 56.0_f32);
        let (x, y) = (work.max.x - w - 24.0, work.max.y - h - 24.0);
        let rect_px = [(x * scale) as i32, (y * scale) as i32, (w * scale) as i32, (h * scale) as i32];
        let force = self.panel_force;
        let (mut update, mut later) = (false, false);
        if let Some(mut hosts) = self.hosts.take() {
            hosts.panel(UPDATE_PANEL, crate::host::PanelKind::Menu, "DesktopShepherd update", rect_px, true, force, |pctx| {
                let frame = egui::Frame::new().fill(crate::theme::menu()).stroke(egui::Stroke::new(1.0_f32, crate::theme::line())).inner_margin(egui::Margin::symmetric(14, 10));
                egui::CentralPanel::default().frame(frame).show(pctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(tf("DesktopShepherd {} is available", &[&rel.version])).size(14.0).color(crate::theme::strong()));
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if ui.button(t("Later")).clicked() {
                                later = true;
                            }
                            if ui.button(egui::RichText::new(t("Update")).strong()).clicked() {
                                update = true;
                            }
                        });
                    });
                });
            });
            self.hosts = Some(hosts);
        }
        if update || later {
            // Either way the note goes; "Update" starts the download and the setup.
            self.layout.settings.skipped_version = rel.version.clone();
            self.mark_dirty();
            if update {
                crate::update::install(rel);
            }
        }
    }

    /// Asked once, before anything goes online: look for new versions once a day?
    #[cfg(windows)]
    pub(super) fn show_updates_ask_toast(&mut self) {
        let scale = desktop::system_scale();
        let work = desktop::work_area_at(Pos2::new(10.0, 10.0), scale);
        let (w, h) = (440.0_f32, 100.0_f32);
        let (x, y) = (work.max.x - w - 24.0, work.max.y - h - 24.0 - 70.0);
        let rect_px = [(x * scale) as i32, (y * scale) as i32, (w * scale) as i32, (h * scale) as i32];
        let force = self.panel_force;
        let mut answer: Option<bool> = None;
        if let Some(mut hosts) = self.hosts.take() {
            hosts.panel(UPDATES_ASK_PANEL, crate::host::PanelKind::Menu, "DesktopShepherd updates question", rect_px, true, force, |pctx| {
                let frame = egui::Frame::new().fill(crate::theme::menu()).stroke(egui::Stroke::new(1.0_f32, crate::theme::line())).inner_margin(egui::Margin::symmetric(14, 10));
                egui::CentralPanel::default().frame(frame).show(pctx, |ui| {
                    ui.label(egui::RichText::new(t("Check once a day for new versions of DesktopShepherd? (Only asks GitHub for the latest version number.)")).size(14.0).color(crate::theme::strong()));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button(egui::RichText::new(t("Yes")).strong()).clicked() {
                            answer = Some(true);
                        }
                        if ui.button(t("No")).clicked() {
                            answer = Some(false);
                        }
                    });
                });
            });
            self.hosts = Some(hosts);
        }
        if let Some(yes) = answer {
            self.layout.settings.check_updates = yes;
            self.layout.settings.updates_asked = true;
            self.mark_dirty();
            self.redraw_all = true;
            crate::runloop::wake_after(Duration::ZERO);
        }
    }

    /// A short message at the bottom of the main monitor.
    #[cfg(windows)]
    pub(super) fn show_note_toast(&mut self, ctx: &egui::Context) {
        let Some((text, at)) = self.note.clone() else { return };
        let left = Duration::from_secs(6).saturating_sub(at.elapsed());
        let scale = desktop::system_scale();
        let work = desktop::work_area_at(Pos2::new(10.0, 10.0), scale);
        let (w, h) = (460.0_f32, 48.0_f32);
        let (x, y) = (work.center().x - w / 2.0, work.max.y - h - 24.0 - 70.0);
        let rect_px = [(x * scale) as i32, (y * scale) as i32, (w * scale) as i32, (h * scale) as i32];
        let force = self.panel_force;
        if let Some(mut hosts) = self.hosts.take() {
            hosts.panel(NOTE_PANEL, crate::host::PanelKind::Menu, "DesktopShepherd note", rect_px, true, force, |pctx| {
                let frame = egui::Frame::new().fill(crate::theme::menu()).stroke(egui::Stroke::new(1.0_f32, crate::theme::line())).inner_margin(egui::Margin::symmetric(14, 10));
                egui::CentralPanel::default().frame(frame).show(pctx, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(&text).size(14.0).color(crate::theme::strong())).truncate());
                });
            });
            self.hosts = Some(hosts);
        }
        ctx.request_repaint_after(left + Duration::from_millis(50));
        crate::runloop::wake_after(left + Duration::from_millis(50));
    }
}

impl DeskApp {
    /// The toasts (update question, note, update offer, "… deleted · Undo"), held back while a
    /// full-screen app runs or the screen is off.
    #[cfg(windows)]
    pub(super) fn show_toasts(&mut self, ctx: &egui::Context) {
        if self.fs_paused || self.asleep {
            // Toasts wait for the end of the full-screen app (a note or the undo window just expires).
            if let Some(h) = self.hosts.as_mut() {
                for p in [UPDATES_ASK_PANEL, NOTE_PANEL, UPDATE_PANEL, UNDO_PANEL] {
                    h.close_panel(p);
                }
            }
        } else {
        // "Version x is available · Update · Later", once per version.
        let offer = crate::update::status().0.filter(|r| r.version != self.layout.settings.skipped_version && self.layout.settings.check_updates && self.layout.settings.updates_asked);
        // The one-time question (nothing is checked until the person answered).
        if self.persist && !crate::store::is_packaged() && !self.layout.settings.updates_asked && self.started_at.elapsed() >= Duration::from_secs(10) {
            self.show_updates_ask_toast();
        } else if self.persist && !crate::store::is_packaged() && !self.layout.settings.updates_asked {
            crate::runloop::wake_after(Duration::from_secs(11) - self.started_at.elapsed().min(Duration::from_secs(10)));
        } else if let Some(h) = self.hosts.as_mut() {
            h.close_panel(UPDATES_ASK_PANEL);
        }
        // A timer that rang (kept until now if a full-screen app was in front).
        if let Some(text) = crate::timer::take_rang() {
            self.note = Some((text, Instant::now()));
        }
        // A short message (a refused rename…) for 6 seconds.
        if self.note.as_ref().map(|(_, t)| t.elapsed() < Duration::from_secs(6)).unwrap_or(false) {
            self.show_note_toast(ctx);
        } else {
            self.note = None;
            if let Some(h) = self.hosts.as_mut() {
                h.close_panel(NOTE_PANEL);
            }
        }
        if let Some(rel) = offer {
            self.show_update_toast(rel);
        } else if let Some(h) = self.hosts.as_mut() {
            h.close_panel(UPDATE_PANEL);
        }
        // "… deleted · Undo" for 8 seconds after a box or a task was deleted.
        if self.last_removal().is_some() {
            self.show_undo_toast(ctx);
        } else if let Some(h) = self.hosts.as_mut() {
            h.close_panel(UNDO_PANEL);
        }
        }
    }
}

/// Which of the two removals "Undo" is for: true = tasks, false = a box; with its age. The newer
/// one wins; one older than `shown` is over.
fn newest_removal(tasks: Option<Duration>, boxes: Option<Duration>, shown: Duration) -> Option<(bool, Duration)> {
    let pick = match (tasks, boxes) {
        (Some(t), Some(b)) if t <= b => (true, t),
        (_, Some(b)) => (false, b),
        (Some(t), None) => (true, t),
        (None, None) => return None,
    };
    (pick.1 < shown).then_some(pick)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_is_for_the_latest_removal() {
        let s = Duration::from_secs;
        assert_eq!(newest_removal(Some(s(1)), Some(s(3)), s(8)), Some((true, s(1))));
        assert_eq!(newest_removal(Some(s(5)), Some(s(3)), s(8)), Some((false, s(3))));
        assert_eq!(newest_removal(Some(s(9)), None, s(8)), None);
        assert_eq!(newest_removal(None, None, s(8)), None);
    }
}
