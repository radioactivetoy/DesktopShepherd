use super::*;

impl DeskApp {
    /// A small note at the bottom of the main monitor after a box was deleted, with "Undo".
    #[cfg(windows)]
    pub(super) fn show_undo_toast(&mut self, ctx: &egui::Context) {
        let Some((f, at)) = self.deleted.last() else { return };
        let name = f.name.clone();
        let left = Duration::from_secs(8).saturating_sub(at.elapsed());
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
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(egui::RichText::new(tf("“{}” deleted", &[&name])).size(14.0).color(crate::theme::strong())).truncate());
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if ui.button(egui::RichText::new(t("Undo")).size(14.0)).clicked() {
                                undo = true;
                            }
                        });
                    });
                });
            });
            self.hosts = Some(hosts);
        }
        if undo {
            let i = self.deleted.len() - 1;
            self.actions.push(Act::RestoreDeleted(i));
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
