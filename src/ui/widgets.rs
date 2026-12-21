//! Shared cell-content rendering (free function, not a method).

use super::*;

/// Magnitude/date columns are right-aligned (header + cells) so their values
/// scan down a single edge.
pub(crate) fn is_numeric_col(c: &TableCol) -> bool {
    matches!(
        c,
        TableCol::Size | TableCol::Seeds | TableCol::Leech | TableCol::Ratio | TableCol::Date
    )
}

pub(crate) fn draw_cell_content(
    ui: &mut egui::Ui,
    c: &TableCol,
    r: &TorrentResult,
    seed: u32,
    _leech: u32,
    fsz: f32,
    pal: &Pal,
) {
    if is_numeric_col(c) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(CELL_PAD_X);
            draw_cell_inner(ui, c, r, seed, fsz, pal);
        });
    } else {
        draw_cell_inner(ui, c, r, seed, fsz, pal);
    }
}

fn draw_cell_inner(
    ui: &mut egui::Ui,
    c: &TableCol,
    r: &TorrentResult,
    seed: u32,
    fsz: f32,
    pal: &Pal,
) {
    // Leading padding is the caller's cell inset (see CELL_PAD_X in results.rs).
    match c {
        TableCol::Tracker => {
            // Grouped by infohash: "Tracker +2" and the rest on hover. The count
            // is worth a column cell of its own only when it is not 1.
            let own = r.tracker.as_deref().unwrap_or("—");
            let text = if r.also_on.is_empty() {
                own.to_string()
            } else {
                format!("{} +{}", own, r.also_on.len())
            };
            let resp = ui.add(
                egui::Label::new(
                    RichText::new(text)
                        .font(FontId::proportional(fsz - 1.0))
                        .color(if r.also_on.is_empty() {
                            pal.sub
                        } else {
                            pal.accent
                        }),
                )
                .truncate(),
            );
            if !r.also_on.is_empty() {
                resp.on_hover_text(format!("Also on: {}", r.also_on.join(", ")));
            }
        }
        TableCol::Size => {
            ui.label(
                RichText::new(r.size.map(fmt_size).unwrap_or_else(|| "—".into()))
                    .font(FontId::monospace(fsz - 0.5))
                    .color(pal.sub),
            );
        }
        TableCol::Seeds => {
            // An indexer that publishes no seeder count (btdig, any DHT index) is
            // unknown, not dead: "0" would claim the swarm is empty.
            let (txt, col) = match r.seeders {
                Some(s) => (s.to_string(), seed_col(s)),
                None => ("—".into(), pal.dim),
            };
            ui.label(
                RichText::new(txt)
                    .font(FontId::monospace(fsz - 0.5))
                    .color(col)
                    .strong(),
            );
        }
        TableCol::Leech => {
            ui.label(
                RichText::new(match r.peers {
                    Some(p) => p.to_string(),
                    None => "—".into(),
                })
                .font(FontId::monospace(fsz - 0.5))
                .color(pal.red),
            );
        }
        TableCol::Ratio => {
            // Seeds per leecher as a number: the old bar-only cell was an
            // unlabelled shape that duplicated the Health dot and could not be
            // compared down the column. ∞ = nobody leaching, — = no data.
            let (txt, col) = match ratio_text(r.seeders, r.peers) {
                Some(t) => (t, seed_col(seed)),
                None => ("—".to_string(), pal.dim),
            };
            let resp = ui.label(
                RichText::new(txt)
                    .font(FontId::monospace(fsz - 0.5))
                    .color(col)
                    .strong(),
            );
            if let (Some(s), Some(p)) = (r.seeders, r.peers) {
                resp.on_hover_text(format!("{s} seeds ÷ {p} leechers"));
            }
        }
        TableCol::Health => {
            let Some(seed) = r.seeders else {
                ui.label(
                    RichText::new("—")
                        .font(FontId::proportional(fsz - 1.0))
                        .color(pal.dim),
                );
                return;
            };
            let dot = if seed > 10 {
                SvgIcon::CircleDot
            } else {
                SvgIcon::Circle
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                svg_icon(ui, dot, ICON_XS, seed_col(seed));
                ui.label(
                    RichText::new(hlth_lbl(seed))
                        .font(FontId::proportional(fsz - 1.0))
                        .strong()
                        .color(seed_col(seed)),
                );
            });
        }
        TableCol::Date => {
            let d = r
                .publish_date
                .as_deref()
                .map(time_ago)
                .unwrap_or_else(|| "—".into());
            ui.label(
                RichText::new(d)
                    .font(FontId::monospace(fsz - 0.5))
                    .color(pal.dim),
            );
        }
        TableCol::Name => {} // handled inline (interaction)
    }
}

/// COSMIC-style pill switch: accent track when on, sliding knob, focus ring.
pub(crate) fn switch(ui: &mut egui::Ui, on: &mut bool, pal: &Pal) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(40.0, 22.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut changed = false;
    if resp.clicked() {
        *on = !*on;
        changed = true;
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.15);
    let track = if *on {
        pal.accent
    } else if resp.hovered() {
        tint(pal.sub, if pal.light { 76 } else { 86 })
    } else {
        tint(pal.sub, if pal.light { 56 } else { 60 })
    };
    let r = rect.height() * 0.5;
    let p = ui.painter();
    if *on {
        p.rect_filled(rect.expand(2.5), r + 2.5, tint(pal.accent, 26));
    }
    p.rect_filled(rect, r, track);
    p.rect_stroke(
        rect,
        r,
        Stroke::new(1.0_f32, if *on { pal.accent } else { pal.glass_border }),
        egui::StrokeKind::Inside,
    );
    let sheen = egui::Rect::from_min_max(
        egui::pos2(rect.left() + r, rect.top() + 2.5),
        egui::pos2(rect.right() - r, rect.top() + 4.5),
    );
    p.rect_filled(sheen, 1.0, tint(Color32::WHITE, 30));
    let knob_r = r - 3.0;
    let inset = knob_r + 2.0;
    let x = egui::lerp((rect.left() + inset)..=(rect.right() - inset), t);
    p.circle_filled(
        egui::pos2(x + 0.5, rect.center().y + 1.0),
        knob_r,
        rgba(0, 0, 0, 46),
    );
    p.circle_filled(
        egui::pos2(x, rect.center().y),
        knob_r,
        if *on { Color32::WHITE } else { pal.text },
    );
    if resp.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            r + 2.0,
            Stroke::new(1.0_f32, pal.accent),
            egui::StrokeKind::Outside,
        );
    }
    changed
}

/// A settings row: label on the left, COSMIC switch on the right.
pub(crate) fn switch_row(
    ui: &mut egui::Ui,
    label: &str,
    tip: &str,
    on: &mut bool,
    pal: &Pal,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let label_resp = ui
            .add(
                egui::Label::new(
                    RichText::new(label)
                        .font(FontId::proportional(12.5))
                        .color(pal.text),
                )
                .sense(egui::Sense::click()),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if label_resp.clicked() {
            *on = !*on;
            changed = true;
        }
        if !tip.is_empty() {
            label_resp.on_hover_text(tip);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(SP1);
            if switch(ui, on, pal) {
                changed = true;
            }
        });
    });
    changed
}

/// One segment in a COSMIC-like segmented control row.
pub(crate) fn segment(ui: &mut egui::Ui, on: bool, label: &str, pal: &Pal) -> egui::Response {
    let mut b = egui::Button::new(
        RichText::new(label)
            .font(FontId::proportional(12.0))
            .color(if on { pal.bg } else { pal.sub }),
    )
    .with_class(button_theme::CHIP);
    if on {
        b = b.with_class(egui::Button::CLASS_SELECTED);
    }
    ui.add(b)
}

/// Content rect inside a row band: the band minus `inset`, never smaller than
/// 1x1. An unclamped `shrink2` on a band narrower or shorter than the insets
/// yields a negative rect that silently draws nothing (a row that looks empty).
pub(crate) fn band_inner(band: egui::Rect, inset: egui::Vec2) -> egui::Rect {
    let inner = band.shrink2(inset);
    egui::Rect::from_min_max(inner.min, inner.max.max(inner.min + egui::vec2(1.0, 1.0)))
}

#[cfg(test)]
mod band_tests {
    use super::*;

    /// Bands exactly as small as their insets must still yield a positive rect:
    /// `shrink2` alone returns zero/negative and the child Ui draws nothing.
    #[test]
    fn a_tiny_band_still_yields_a_drawable_inner_rect() {
        // RSS feed row (10,7) and Favorites band (16,10)
        for inset in [egui::vec2(10.0, 7.0), egui::vec2(16.0, 10.0)] {
            for (w, h) in [(200.0, 40.0), (20.0, 14.0), (12.0, 14.0), (4.0, 4.0)] {
                let band = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(w, h));
                let inner = band_inner(band, inset);
                assert!(
                    inner.width() >= 1.0 && inner.height() >= 1.0,
                    "band {w}x{h} inset {inset:?} -> {}x{}",
                    inner.width(),
                    inner.height()
                );
            }
        }
    }
}

/// Seeds-per-leecher label: one decimal, `∞` when nobody is leaching and the
/// swarm is alive, None when the indexer published no seeder/leecher counts.
pub(crate) fn ratio_text(seeders: Option<u32>, peers: Option<u32>) -> Option<String> {
    let s = seeders?;
    let p = peers?;
    if p == 0 {
        Some(if s > 0 {
            "∞".to_string()
        } else {
            "—".to_string()
        })
    } else {
        Some(format!("{:.1}", s as f32 / p as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::ratio_text;

    #[test]
    fn ratio_text_reads_as_seeds_per_leecher() {
        assert_eq!(ratio_text(Some(50), Some(5)).as_deref(), Some("10.0"));
        assert_eq!(ratio_text(Some(1), Some(3)).as_deref(), Some("0.3"));
        assert_eq!(ratio_text(Some(20), Some(0)).as_deref(), Some("∞"));
        assert_eq!(ratio_text(Some(0), Some(0)).as_deref(), Some("—"));
        assert_eq!(ratio_text(None, Some(4)), None);
    }
}
