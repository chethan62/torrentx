//! Watches tab: saved searches and their background-poll state.

use super::*;
use crate::app::App;
use crate::watch::SavedWatch;

enum Act {
    Check,
    Open,
    Delete,
}

fn elapsed_label(d: std::time::Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        "just now".into()
    } else if s < 3600 {
        format!("{}m ago", s / 60)
    } else if s < 86_400 {
        format!("{}h ago", s / 3600)
    } else {
        format!("{}d ago", s / 86_400)
    }
}

impl App {
    pub(crate) fn draw_watches(&mut self, ui: &mut egui::Ui) {
        let fs = self.cfg.font_size;
        self.watch.sync(self.cfg.watches.len());
        ui.add_space(SP4);
        ui.horizontal(|ui| {
            ui.add_space(SP5);
            ui.label(
                RichText::new(format!("Watches  ({})", self.cfg.watches.len()))
                    .font(FontId::proportional(18.0))
                    .color(self.pal.text)
                    .strong(),
            );
        });

        if self.cfg.watches.is_empty() {
            ui.add_space(SP7 * 2.0);
            ui.vertical_centered(|ui| {
                ui.add(svg_image(SvgIcon::Bell, 42.0, self.pal.accent));
                ui.add_space(SP4);
                lbl(ui, "No saved searches yet", self.pal.sub, 18.0);
                ui.add_space(SP3);
                lbl(
                    ui,
                    "Run a search, then press Save search to watch for new releases",
                    self.pal.dim,
                    fs,
                );
            });
            return;
        }

        ui.add_space(SP3);
        let len = self.cfg.watches.len();
        let mut action: Option<(usize, Act)> = None;
        let mut turned_on: Option<usize> = None;
        let btn = |ui: &mut egui::Ui, label: &str, col: Color32, tip: &str| -> bool {
            ui.add(
                egui::Button::new(
                    RichText::new(label)
                        .font(FontId::proportional(fs - 1.5))
                        .color(col),
                )
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::new(1.0_f32, tint(col, 90)))
                .corner_radius(R_SM),
            )
            .on_hover_text(tip)
            .clicked()
        };

        egui::ScrollArea::vertical()
            .id_salt("watches_list")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.add_space(SP2);
                for i in 0..len {
                    let pal = self.pal.clone();
                    let status = self
                        .watch
                        .status
                        .get(i)
                        .cloned()
                        .unwrap_or(FeedStatus::Idle);
                    let err = self.watch.errors.get(i).cloned().flatten();
                    let unseen = self.watch.last_new.get(i).copied().unwrap_or(0);
                    let elapsed = self
                        .watch
                        .last_refresh
                        .get(i)
                        .map(|t| t.elapsed())
                        .unwrap_or_default();

                    egui::Frame::NONE
                        .fill(tint(pal.surface, 188))
                        .corner_radius(R_LG)
                        .stroke(Stroke::new(1.0_f32, pal.glass_border))
                        .inner_margin(margin(SP5, SP4))
                        .outer_margin(margin(SP5, 0.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(SP3, SP2);
                                let name_resp = ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.cfg.watches[i].name)
                                            .desired_width(ui.available_width().clamp(160.0, 340.0))
                                            .font(FontId::proportional(fs)),
                                    )
                                    .on_hover_text("Watch name");
                                if name_resp.changed() {
                                    // Reuse the filter-bar debounce: write once
                                    // 400 ms after typing stops, flush on blur or
                                    // close/SIGTERM instead of fsync per key.
                                    self.ui.filter_change_at = Some(Instant::now());
                                }
                                if name_resp.lost_focus()
                                    && self.ui.filter_change_at.take().is_some()
                                {
                                    let _ = save_cfg(&self.cfg);
                                }
                                if unseen > 0 {
                                    egui::Frame::NONE
                                        .fill(tint(pal.accent, 36))
                                        .corner_radius(R_SM)
                                        .inner_margin(margin(SP2, SP1))
                                        .show(ui, |ui| {
                                            lbl(
                                                ui,
                                                &format!("+{unseen} new"),
                                                pal.accent,
                                                fs - 2.5,
                                            );
                                        });
                                }

                                let mut enabled = self.cfg.watches[i].enabled;
                                let sw = ui.horizontal(|ui| {
                                    let changed = switch(ui, &mut enabled, &pal);
                                    ui.add_space(SP1);
                                    lbl(ui, "Enabled", pal.text, fs - 1.5);
                                    changed
                                });
                                if sw.inner {
                                    self.cfg.watches[i].enabled = enabled;
                                    let _ = save_cfg(&self.cfg);
                                    if enabled {
                                        turned_on = Some(i);
                                    }
                                }

                                if btn(ui, "Check now", pal.text, "Poll this watch now") {
                                    action = Some((i, Act::Check));
                                }
                                if btn(
                                    ui,
                                    "Open results",
                                    pal.accent,
                                    "Run this watch's search in the Search tab",
                                ) {
                                    action = Some((i, Act::Open));
                                }
                                ui.add_space(SP4);
                                if btn(ui, "Delete", pal.red, "Remove this watch") {
                                    action = Some((i, Act::Delete));
                                }
                            });

                            let w = &self.cfg.watches[i];
                            ui.add_space(SP3);
                            let summary = format!(
                                "{}  \u{00b7}  {}  \u{00b7}  {}",
                                w.query,
                                w.category,
                                crate::watch::filter_summary(&w.filters)
                            );
                            lbl(ui, &summary, pal.sub, fs - 1.0);

                            ui.add_space(SP2);
                            let (text, col) = match status {
                                FeedStatus::Loading => ("Checking\u{2026}".to_string(), pal.accent),
                                FeedStatus::Error => {
                                    (err.unwrap_or_else(|| "Check failed".to_string()), pal.red)
                                }
                                FeedStatus::Ok => (
                                    if unseen > 0 {
                                        format!(
                                            "Checked {}  \u{00b7} +{unseen} new",
                                            elapsed_label(elapsed)
                                        )
                                    } else {
                                        format!(
                                            "Checked {}  \u{00b7} no new",
                                            elapsed_label(elapsed)
                                        )
                                    },
                                    if unseen > 0 { pal.accent } else { pal.dim },
                                ),
                                FeedStatus::Idle => {
                                    ("Waiting for first check".to_string(), pal.dim)
                                }
                            };
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = SP2;
                                svg_icon(ui, SvgIcon::Circle, fs - 5.0, col);
                                lbl(ui, &text, col, fs - 1.5);
                            });
                        });
                    ui.add_space(SP3);
                }
            });

        match action {
            Some((i, Act::Check)) => self.refresh_watch(i),
            Some((i, Act::Open)) => {
                self.open_watch_results(i);
            }
            Some((i, Act::Delete)) if i < self.cfg.watches.len() => {
                let w: SavedWatch = self.cfg.watches.remove(i);
                self.watch.remove(i);
                let _ = save_cfg(&self.cfg);
                self.watch.sync(self.cfg.watches.len());
                self.toast(
                    &format!("Removed watch \u{201c}{}\u{201d}", w.name),
                    self.pal.yellow,
                );
            }
            Some((_, Act::Delete)) | None => {}
        }
        if let Some(i) = turned_on
            && i < self.cfg.watches.len()
        {
            self.refresh_watch(i);
        }
    }
}
