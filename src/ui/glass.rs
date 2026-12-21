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
