//! Shared cell-content rendering (free function, not a method).

use super::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

/// Small stack buffer for per-cell formatted numbers/sizes/dates, so drawing a
/// row does not allocate a `String` for every column on every frame.
struct FmtBuf {
    buf: [u8; 128],
    len: usize,
}
impl FmtBuf {
    fn new() -> Self {
        Self {
            buf: [0; 128],
            len: 0,
        }
    }
    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}
impl std::fmt::Write for FmtBuf {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let b = s.as_bytes();
        let n = b.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&b[..n]);
        self.len += n;
        Ok(())
    }
}

/// A laid-out galley cached per `(text, font, colour, width, layout)` so a
/// repaint reuses `Arc<Galley>` instead of building `RichText`/`LayoutJob`
/// (which allocates a `String` per label) and re-running egui's galley cache.
/// Thread-local: galleys belong to the live egui context (keyed by its
/// address); capped so old searches' rows don't pile up forever.
struct GalleyEntry {
    ctx: usize,
    text: String,
    font: FontId,
    color: Color32,
    width: f32,
    ppp: f32,
    extra: f32,
    wrap: u8,
    halign: u8,
    justify: bool,
    valign: u8,
    strong: bool,
    galley: Arc<egui::Galley>,
}
thread_local! {
    static GALLEY_CACHE: RefCell<(HashMap<u64, Vec<GalleyEntry>>, usize)> =
        RefCell::new((HashMap::new(), 0));
}

fn align_code(a: egui::Align) -> u8 {
    match a {
        egui::Align::Min => 0,
        egui::Align::Center => 1,
        egui::Align::Max => 2,
    }
}

fn cached_galley(
    ui: &egui::Ui,
    text: &str,
    font: FontId,
    color: Color32,
    strong: bool,
    truncate: bool,
) -> Arc<egui::Galley> {
    let wrap_mode = if truncate {
        egui::TextWrapMode::Truncate
    } else {
        ui.wrap_mode()
    };
    let wrap = match wrap_mode {
        egui::TextWrapMode::Extend => 0u8,
        egui::TextWrapMode::Wrap => 1u8,
        egui::TextWrapMode::Truncate => 2u8,
    };
    let ctx = ui.ctx() as *const egui::Context as usize;
    let ppp = ui.ctx().pixels_per_point();
    let width = ui.available_width();
    let halign = align_code(ui.layout().horizontal_placement());
    let justify = ui.layout().horizontal_justify();
    let valign = align_code(ui.text_valign());
    let extra = ui.style().spacing.extra_text_line_spacing;
    let hash = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        ctx.hash(&mut h);
        text.hash(&mut h);
        font.size.to_bits().hash(&mut h);
        match &font.family {
            egui::FontFamily::Proportional => 0u8.hash(&mut h),
            egui::FontFamily::Monospace => 1u8.hash(&mut h),
            egui::FontFamily::Name(n) => {
                2u8.hash(&mut h);
                n.hash(&mut h);
            }
        }
        color.r().hash(&mut h);
        color.g().hash(&mut h);
        color.b().hash(&mut h);
        color.a().hash(&mut h);
        width.to_bits().hash(&mut h);
        ppp.to_bits().hash(&mut h);
        extra.to_bits().hash(&mut h);
        wrap.hash(&mut h);
        halign.hash(&mut h);
        justify.hash(&mut h);
        valign.hash(&mut h);
        strong.hash(&mut h);
        h.finish()
    };
    let hit = GALLEY_CACHE.with(|c| {
        let cache = c.borrow();
        cache.0.get(&hash).and_then(|bucket| {
            bucket
                .iter()
                .find(|e| {
                    e.ctx == ctx
                        && e.text == text
                        && e.font == font
                        && e.color == color
                        && e.width == width
                        && e.ppp == ppp
                        && e.extra == extra
                        && e.wrap == wrap
                        && e.halign == halign
                        && e.justify == justify
                        && e.valign == valign
                        && e.strong == strong
                })
                .map(|e| Arc::clone(&e.galley))
        })
    });
    if let Some(g) = hit {
        return g;
    }
    let mut rich = RichText::new(text).font(font.clone()).color(color);
    if strong {
        rich = rich.strong();
    }
    let widget: egui::WidgetText = rich.into();
    let mut job = Arc::unwrap_or_clone(widget.into_layout_job(
        ui.style(),
        egui::FontSelection::Default,
        ui.text_valign(),
    ));
    match wrap {
        0 => job.wrap.max_width = f32::INFINITY,
        1 => job.wrap.max_width = width,
        _ => {
            job.wrap.max_width = width;
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
        }
    }
    job.halign = ui.layout().horizontal_placement();
    job.justify = justify;
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    GALLEY_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        if cache.1 >= 2048 {
            cache.0.clear();
            cache.1 = 0;
        }
        cache.0.entry(hash).or_default().push(GalleyEntry {
            ctx,
            text: text.to_owned(),
            font,
            color,
            width,
            ppp,
            extra,
            wrap,
            halign,
            justify,
            valign,
            strong,
            galley: Arc::clone(&galley),
        });
        cache.1 += 1;
    });
    galley
}

/// Drop-in replacement for `ui.add(Label::new(RichText::new(text).font(...)
/// .color(...)))`, reusing a cached galley so repaints don't allocate the
/// label text or rebuild the layout job. `truncate` = `.truncate()`.
pub(crate) fn cached_label(
    ui: &mut egui::Ui,
    text: &str,
    font: FontId,
    color: Color32,
    strong: bool,
    truncate: bool,
) -> egui::Response {
    let galley = cached_galley(ui, text, font, color, strong, truncate);
    ui.add(egui::Label::new(galley))
}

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

fn write_size(out: &mut impl std::fmt::Write, bytes: u64) {
    if bytes >= 1_073_741_824 {
        let _ = write!(out, "{:.2} GB", bytes as f64 / 1_073_741_824.0);
    } else if bytes >= 1_048_576 {
        let _ = write!(out, "{:.0} MB", bytes as f64 / 1_048_576.0);
    } else if bytes >= 1_024 {
        let _ = write!(out, "{:.0} KB", bytes as f64 / 1_024.0);
    } else {
        let _ = write!(out, "{bytes} B");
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
            let mut buf = FmtBuf::new();
            let text = if r.also_on.is_empty() {
                own
            } else {
                let _ = write!(buf, "{} +{}", own, r.also_on.len());
                buf.as_str()
            };
            let col = if r.also_on.is_empty() {
                pal.sub
            } else {
                pal.accent
            };
            let resp = cached_label(ui, text, FontId::proportional(fsz - 1.0), col, false, true);
            if !r.also_on.is_empty() {
                let also = &r.also_on;
                resp.on_hover_ui(|ui| {
                    ui.label(format!("Also on: {}", also.join(", ")));
                });
            }
        }
        TableCol::Size => {
            if let Some(sz) = r.size {
                let mut buf = FmtBuf::new();
                write_size(&mut buf, sz);
                cached_label(
                    ui,
                    buf.as_str(),
                    FontId::monospace(fsz - 0.5),
                    pal.sub,
                    false,
                    false,
                );
            } else {
                cached_label(ui, "—", FontId::monospace(fsz - 0.5), pal.sub, false, false);
            }
        }
        TableCol::Seeds => {
            // An indexer that publishes no seeder count (btdig, any DHT index) is
            // unknown, not dead: "0" would claim the swarm is empty.
            if let Some(s) = r.seeders {
                let mut buf = FmtBuf::new();
                let _ = write!(buf, "{s}");
                cached_label(
                    ui,
                    buf.as_str(),
                    FontId::monospace(fsz - 0.5),
                    seed_col_on(s, pal),
                    true,
                    false,
                );
            } else {
                cached_label(ui, "—", FontId::monospace(fsz - 0.5), pal.dim, true, false);
            }
        }
        TableCol::Leech => {
            if let Some(p) = r.peers {
                let mut buf = FmtBuf::new();
                let _ = write!(buf, "{p}");
                cached_label(
                    ui,
                    buf.as_str(),
                    FontId::monospace(fsz - 0.5),
                    pal.red,
                    false,
                    false,
                );
            } else {
                cached_label(ui, "—", FontId::monospace(fsz - 0.5), pal.red, false, false);
            }
        }
        TableCol::Ratio => {
            // Seeds per leecher as a number: the old bar-only cell was an
            // unlabelled shape that duplicated the Health dot and could not be
            // compared down the column. ∞ = nobody leaching, — = no data.
            let mut buf = FmtBuf::new();
            let known = write_ratio(&mut buf, r.seeders, r.peers);
            let (text, col) = if known.is_some() {
                (buf.as_str(), seed_col_on(seed, pal))
            } else {
                ("—", pal.dim)
            };
            let resp = cached_label(ui, text, FontId::monospace(fsz - 0.5), col, true, false);
            if let (Some(s), Some(p)) = (r.seeders, r.peers) {
                resp.on_hover_ui(|ui| {
                    ui.label(format!("{s} seeds ÷ {p} leechers"));
                });
            }
        }
        TableCol::Health => {
            let Some(seed) = r.seeders else {
                cached_label(
                    ui,
                    "—",
                    FontId::proportional(fsz - 1.0),
                    pal.dim,
                    false,
                    false,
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
                svg_icon(ui, dot, ICON_XS, seed_col_on(seed, pal));
                cached_label(
                    ui,
                    hlth_lbl(seed),
                    FontId::proportional(fsz - 1.0),
                    seed_col_on(seed, pal),
                    true,
                    false,
                );
            });
        }
        TableCol::Date => {
            let mut buf = FmtBuf::new();
            let d = match r.publish_date.as_deref() {
                Some(pd) => {
                    crate::jackett::time_ago_into(pd, &mut buf);
                    buf.as_str()
                }
                None => "—",
            };
            cached_label(ui, d, FontId::monospace(fsz - 0.5), pal.dim, false, false);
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
fn write_ratio(
    out: &mut impl std::fmt::Write,
    seeders: Option<u32>,
    peers: Option<u32>,
) -> Option<bool> {
    let s = seeders?;
    let p = peers?;
    if p == 0 {
        let _ = out.write_str(if s > 0 { "∞" } else { "—" });
        Some(true)
    } else {
        let _ = write!(out, "{:.1}", s as f32 / p as f32);
        Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::{FmtBuf, write_ratio};

    #[test]
    fn cell_galleys_are_cached_and_colour_keyed() {
        use super::cached_galley;
        use eframe::egui::{self, Color32, FontId};
        let ctx = egui::Context::default();
        let mut g1 = None;
        let mut g2 = None;
        let mut g3 = None;
        let mut full = ctx.run_ui(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let font = FontId::monospace(13.5);
                g1 = Some(cached_galley(
                    ui,
                    "1.86 GB",
                    font.clone(),
                    Color32::RED,
                    false,
                    false,
                ));
                g2 = Some(cached_galley(
                    ui,
                    "1.86 GB",
                    font.clone(),
                    Color32::RED,
                    false,
                    false,
                ));
                g3 = Some(cached_galley(
                    ui,
                    "1.86 GB",
                    font,
                    Color32::GREEN,
                    false,
                    false,
                ));
            });
        });
        full.textures_delta.clear();
        let (g1, g2, g3) = (g1.unwrap(), g2.unwrap(), g3.unwrap());
        assert!(
            std::sync::Arc::ptr_eq(&g1, &g2),
            "same text/font/colour reuses galley"
        );
        assert!(
            !std::sync::Arc::ptr_eq(&g1, &g3),
            "colour is part of the galley key"
        );
        assert_eq!(g1.text(), "1.86 GB");
    }

    #[test]
    fn ratio_text_reads_as_seeds_per_leecher() {
        let r = |s, p| {
            let mut b = FmtBuf::new();
            write_ratio(&mut b, s, p).map(|_| b.as_str().to_string())
        };
        assert_eq!(r(Some(50), Some(5)).as_deref(), Some("10.0"));
        assert_eq!(r(Some(1), Some(3)).as_deref(), Some("0.3"));
        assert_eq!(r(Some(20), Some(0)).as_deref(), Some("∞"));
        assert_eq!(r(Some(0), Some(0)).as_deref(), Some("—"));
        assert_eq!(r(None, Some(4)), None);
    }
}
