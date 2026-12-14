//! search drawing methods (split out for readability).

use super::*;

use crate::app::App;

impl App {
    pub(crate) fn draw_history_dropdown(
        &mut self,
        ctx: &egui::Context,
        bar_rect: egui::Rect,
        fs: f32,
    ) {
        if self.ui.show_hist && !self.cfg.history.is_empty() {
            let scr = ctx.input(|i| i.viewport_rect());
            // Clamp the dropdown to the viewport: never start left of the
            // window and never extend past the right edge (overflow bug at
            // narrow widths / when the search bar is scrolled).
            let w = bar_rect.width().max(280.0).min(scr.width() - 16.0);
            let x = bar_rect.min.x.clamp(8.0, (scr.max.x - w - 8.0).max(8.0));
            let pos = egui::pos2(x, bar_rect.max.y + 4.0);
            let hist = self.cfg.history.clone();
            let mut clicked: Option<String> = None;
            let mut deleted: Option<String> = None;
            let mut clear_all = false;

            let area = egui::Area::new(egui::Id::unique("hist_dd"))
                .fixed_pos(pos)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(self.pal.surface)
                        .corner_radius(PANEL_RADIUS)
                        .stroke(Stroke::new(1.0_f32, self.pal.accent))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 4],
                            blur: 12,
                            spread: 0,
                            color: rgba(0, 0, 0, 70),
                        })
                        .inner_margin(margin(SP4, SP3))
                        .show(ui, |ui| {
                            ui.set_width(w);
                            ui.horizontal_wrapped(|ui| {
                                lbl(ui, "Recent searches", self.pal.dim, 11.0);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("clear all")
                                                        .size(11.0)
                                                        .color(self.pal.dim),
                                                )
                                                .with_class(button_theme::GHOST),
                                            )
                                            .clicked()
                                        {
                                            clear_all = true;
                                        }
                                    },
                                );
                            });
                            ui.add_space(SP2);
                            // Show the whole stored history (20 entries), not the
                            // first 10 — the rest was unreachable. Capped to the
                            // space actually under the dropdown, not a fixed 320:
                            // 12 rows measure 332 pt, so a 320 cap drew a bar for
                            // a list that fits the window — the scrollbar the user
                            // saw. Whatever still does not fit scrolls.
                            let list_h = (scr.max.y - pos.y - 24.0).max(160.0);
                            // The theme's scrollbars are floating: dormant until
                            // hovered, so a 30-entry history showed 14 rows and no
                            // bar at all — nothing said the rest existed. Solid
                            // bars stay visible (same fix as the results table).
                            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                            ui.visuals_mut().widgets.inactive.bg_fill = self.pal.dim;
                            ui.visuals_mut().widgets.hovered.bg_fill = self.pal.sub;
                            egui::ScrollArea::vertical()
                                .id_salt("hist_list")
                                .max_height(list_h)
                                .show(ui, |ui| {
                                    for h in hist.iter() {
                                        // One row: the entry fills the width, the
                                        // remove × sits at its right edge. The
                                        // wrapping row + right-to-left layout pushed
                                        // the × onto its own line, so every entry
                                        // was twice as tall and misaligned.
                                        ui.horizontal(|ui| {
                                            let gap = ui.spacing().item_spacing.x;
                                            // The remove button's real width is its 18 px
                                            // min_size PLUS the GHOST class's inner margin
                                            // (button_padding each side). Reserving 18 alone
                                            // left every row 8 px (item_spacing) too wide;
                                            // inside the ScrollArea that fed back — the next
                                            // row's available_width() grew by 8, so entries
                                            // drifted right row by row.
                                            let x_w = 18.0 + 2.0 * ui.spacing().button_padding.x;
                                            let bw = (ui.available_width() - x_w - gap).max(80.0);
                                            // A Button's own layout is `left_to_right` with
                                            // `main_align: Center`, so a button stretched to
                                            // `bw` centred its label mid-row — and each row
                                            // inside the ScrollArea grew by `pad` (8.8 px),
                                            // drifting right. Put the button in a left-aligned
                                            // layout so the label sits at the row's start.
                                            let btn = ui
                                                .with_layout(
                                                    egui::Layout::left_to_right(
                                                        egui::Align::Center,
                                                    )
                                                    .with_main_align(egui::Align::Min),
                                                    |ui| {
                                                        ui.add(
                                                            egui::Button::new(
                                                                RichText::new(h.as_str())
                                                                    .font(FontId::proportional(fs))
                                                                    .color(self.pal.text),
                                                            )
                                                            .with_class(button_theme::GHOST)
                                                            .min_size(egui::vec2(bw, 24.0)),
                                                        )
                                                    },
                                                )
                                                .inner;
                                            if btn.clicked() {
                                                clicked = Some(h.clone());
                                            }
                                            if ui
                                                .add(
                                                    egui::Button::new(svg_image(
                                                        SvgIcon::Close,
                                                        10.0,
                                                        self.pal.dim,
                                                    ))
                                                    .with_class(button_theme::GHOST)
                                                    .min_size(egui::vec2(18.0, 18.0)),
                                                )
                                                .on_hover_text("Remove")
                                                .clicked()
                                            {
                                                deleted = Some(h.clone());
                                            }
                                        });
                                    }
                                }); // end history ScrollArea
                        });
                });
            self.ui.hist_rect = Some(area.response.rect);
            if let Some(h) = clicked {
                self.search.query = h;
                self.ui.show_hist = false;
                self.do_search();
            }
            if let Some(h) = deleted {
                self.cfg.history.retain(|x| x != &h);
                let _ = save_cfg(&self.cfg);
            }
            if clear_all {
                self.cfg.history.clear();
                let _ = save_cfg(&self.cfg);
                self.ui.show_hist = false;
            }
        } else {
            self.ui.hist_rect = None;
        }
    }
}
