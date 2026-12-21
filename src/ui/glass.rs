//! Frosted-glass surfaces: a faint ambient backdrop plus translucent panel,
//! window and card frames. egui has no backdrop blur of its own, so the glass
//! look comes from soft radial wash behind semi-opaque fills, light hairline
//! borders and restrained shadows instead of opaque flat rectangles.

use super::*;
use crate::themes::Pal;

/// Full-window ambient wash on the background layer. Panels with translucent
/// fills let it show through; opaque closes (popups) still sit cleanly on top.
pub(crate) fn paint_backdrop(ctx: &egui::Context, pal: &Pal) {
    let rect = ctx.content_rect();
    if !rect.is_positive() {
        return;
    }
    let p = ctx.layer_painter(egui::LayerId::background());
    p.rect_filled(rect, 0.0, pal.bg);
    let strength = if pal.light { 0.55 } else { 1.0 };
    glow(
        &p,
        egui::pos2(rect.left() + rect.width() * 0.16, rect.top()),
        rect.width().max(rect.height()) * 0.72,
        tint(pal.accent, (92.0 * strength) as u8),
    );
    glow(
        &p,
        egui::pos2(
            rect.right() - rect.width() * 0.08,
            rect.bottom() - rect.height() * 0.04,
        ),
        rect.width().max(rect.height()) * 0.62,
        tint(pal.accent, (62.0 * strength) as u8),
    );
    glow(
        &p,
        egui::pos2(
            rect.right() - rect.width() * 0.28,
            rect.top() + rect.height() * 0.22,
        ),
        rect.width().max(rect.height()) * 0.42,
        tint(pal.green, (20.0 * strength) as u8),
    );
}

/// Specular sheen, bevel rim and pointer-following glint on a glass rect.
/// Draws only in the border band (top ~6 px, bottom 3 px) so it stays clear of
/// padded content while making the surface read as a lens rather than a flat
/// card. `pointer` drives the highlight along the top edge on hover.
pub(crate) fn liquid_edges(
    painter: &egui::Painter,
    rect: egui::Rect,
    radius: f32,
    pal: &Pal,
    pointer: Option<egui::Pos2>,
    strength: f32,
) {
    if !rect.is_positive() {
        return;
    }
    let r = radius.min(rect.height() * 0.5);
    let hover = pointer.is_some_and(|p| rect.contains(p));
    let k = strength * if hover { 1.0 } else { 0.65 };
    // Outer rim: a cool-white hairline like light catching an edge.
    painter.rect_stroke(
        rect.shrink(0.5),
        r,
        Stroke::new(1.0_f32, rgba(255, 255, 255, (130.0 * k) as u8)),
        egui::StrokeKind::Inside,
    );
    // Inner chromatic lens edge: accent tint 2 px in.
    painter.rect_stroke(
        rect.shrink(2.0),
        (r - 2.0).max(0.0),
        Stroke::new(1.0_f32, tint(pal.accent, (58.0 * k) as u8)),
        egui::StrokeKind::Inside,
    );
    // Bottom refraction shadow: the curved edge darkens where light exits.
    let bottom = egui::Rect::from_min_max(
        egui::pos2(rect.left() + r, rect.bottom() - 3.0),
        egui::pos2(rect.right() - r, rect.bottom() - 1.0),
    );
    painter.rect_filled(
        bottom,
        1.0,
        rgba(
            0,
            0,
            0,
            if pal.light {
                (16.0 * k) as u8
            } else {
                (60.0 * k) as u8
            },
        ),
    );
    // Top bevel sheen band inside the glass.
    let sheen = egui::Rect::from_min_max(
        egui::pos2(rect.left() + r, rect.top() + 1.5),
        egui::pos2(rect.right() - r, rect.top() + 6.0),
    );
    painter.rect_filled(
        sheen,
        2.0,
        tint(
            Color32::WHITE,
            if pal.light {
                (70.0 * k) as u8
            } else {
                (34.0 * k) as u8
            },
        ),
    );
    // Specular glint: sits top-left at rest and slides toward the pointer on
    // hover, so controls energize with light instead of just fading. Three
    // nested bars feather the ends instead of stopping like a hard line.
    let t = pointer
        .filter(|p| rect.contains(*p))
        .map(|p| ((p.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0))
        .unwrap_or(0.22);
    let gw = (rect.width() * 0.22).clamp(32.0, 180.0);
    let inner_w = (rect.width() - 2.0 * r - gw).max(0.0);
    let cx = rect.left() + r + gw * 0.5 + inner_w * t;
    let base = (150.0 * k) as u8;
    for (frac, alpha_mul) in [(1.0_f32, 0.28_f32), (0.62, 0.55), (0.30, 1.0)] {
        let w = gw * frac;
        let bar = egui::Rect::from_min_size(
            egui::pos2(cx - w * 0.5, rect.top() + 1.0),
            egui::vec2(w, 2.4),
        );
        painter.rect_filled(
            bar,
            1.2,
            tint(Color32::WHITE, (base as f32 * alpha_mul) as u8),
        );
    }
}

/// Soft radial glow from a coloured centre to transparent edge.
fn glow(painter: &egui::Painter, center: egui::Pos2, radius: f32, color: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    let steps = 40usize;
    for i in 0..steps {
        let a = i as f32 / steps as f32 * std::f32::consts::TAU;
        let pos = center + egui::vec2(a.cos(), a.sin()) * radius;
        mesh.colored_vertex(pos, Color32::TRANSPARENT);
    }
    for i in 0..steps {
        mesh.add_triangle(0, 1 + i as u32, 1 + ((i + 1) % steps) as u32);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Floating window: the strongest glass layer, with a soft lift shadow.
pub(crate) fn glass_window_frame(pal: &Pal) -> egui::Frame {
    egui::Frame::NONE
        .fill(pal.glass_window)
        .corner_radius(R_LG)
        .stroke(Stroke::new(1.0_f32, pal.glass_border))
        .shadow(egui::epaint::Shadow {
            offset: [0, 10],
            blur: 32,
            spread: 0,
            color: rgba(0, 0, 0, if pal.light { 36 } else { 120 }),
        })
        .inner_margin(margin(SP5, SP4))
}

/// Framed chrome such as the header, status bar and side detail panes.
pub(crate) fn glass_panel_frame(pal: &Pal) -> egui::Frame {
    egui::Frame::NONE
        .fill(pal.glass_panel)
        .stroke(Stroke::new(1.0_f32, pal.glass_border))
}

/// In-page card / filter container — lighter than a window, so the backdrop
/// still reads through it.
pub(crate) fn glass_card_frame(pal: &Pal) -> egui::Frame {
    egui::Frame::NONE
        .fill(pal.glass_card)
        .corner_radius(R_MD)
        .stroke(Stroke::new(1.0_f32, pal.glass_border))
        .inner_margin(margin(SP4, SP3))
}
