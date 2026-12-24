//! Results table + detail panel drawing methods.

use super::*;

use crate::app::App;

/// The clickable part of a table cell.
///
/// egui_extras puts each column's resize handle in the gap to the cell's right and
/// registers it BEFORE the cell closure runs, so a full-cell `ui.interact` added
/// inside the closure sits on top of it: dragging the divider selected a row (or
/// re-sorted the table) instead of resizing, and the cursor never showed the
/// resize arrow. Excluding the handle band gives the drag back to the table.
fn cell_rect(ui: &egui::Ui) -> egui::Rect {
    let grab = ui.style().interaction.resize_grab_radius_side + 1.0;
    let mut r = ui.max_rect();
    r.max.x = (r.max.x - grab).max(r.min.x + 1.0);
    r
}

/// Width of the trailing Actions column: 5 × 32 pt buttons + 4 × 8 pt gaps +
/// 10 pt pad on each side (was 190, which clipped the Info button into the
/// column separator).
const ACTION_COL_W: f32 = 210.0;
/// Narrowest the Actions column may compress to before a horizontal bar would
/// be preferred (matches the column's own `at_least` floor).
const ACTION_COL_W_MIN: f32 = 202.0;
/// Phone width: the row drops Copy and Detail (a tap on the row opens the
/// panel), so three buttons fit in this instead of five.
const ACTION_COL_W_PHONE: f32 = 124.0;
/// Narrowest a column can be dragged, and the widest (Excel clamps to 255 chars).
const COL_MIN_W: f32 = 60.0;
const COL_MAX_W: f32 = 900.0;
/// Below this viewport width the results table drops to the four essential
/// columns (Name, Size, Seeds, Actions) so the title stays readable instead of
/// squeezing nine columns; at 950 pt+ the full set still fits (1084 px window
/// is ~985 pt).
const RESULTS_COMPACT_W: f32 = 950.0;
/// Half-width of a column separator's grab band.
const COL_GRAB_W: f32 = 4.0;
/// Height reserved under the table for the horizontal scrollbar.
const HSCROLL_ROOM: f32 = 20.0;
/// Height of the draggable header band for column separators.
const COL_HANDLE_H: f32 = 30.0;

/// Height the table may use, with room reserved under it for the horizontal
/// scrollbar. Clamped at 1: opening the detail panel in a short window leaves
/// less than `HSCROLL_ROOM` and an unclamped subtraction handed egui a
/// negative height, which panics in its layout pass (`Negative size: [0.0 -20.0]`).
fn table_viewport_h(available: f32) -> f32 {
    (available - HSCROLL_ROOM).max(1.0)
}

/// The width the results table is actually sized to, given the panel's inner
/// width and the vertical bar's reserve. The phone column fit and `table_w`
/// MUST share this number: fitting to `viewport - bar` alone made the columns
/// 20 pt wider than the scroll area, which clipped the `Actions` header to
/// `Action:` at 412 pt while every unit test still passed.
pub(crate) fn table_width_budget(viewport_w: f32, scroll_bar_w: f32) -> f32 {
    (viewport_w - scroll_bar_w - HSCROLL_ROOM).max(1.0)
}

/// Horizontal space egui_extras reserves ON TOP of the column widths. It
/// ignores `item_spacing`: the table lays `visuals().table.cell_margin` around
/// every column (both sides) plus the separator stroke between columns. Using
/// `item_spacing.x` got the right number only while the default cell margin
/// happened to equal it; any theme/style change would under-reserve and clip
/// the last column. Read the live style via [`table_gaps`].
pub(crate) fn table_gaps_for(cell_margin_x: f32, sep_w: f32, ncols: usize) -> f32 {
    cell_margin_x * ncols as f32 + sep_w * ncols.saturating_sub(1) as f32
}

/// Gap width for `ncols` columns in the current egui table style.
pub(crate) fn table_gaps(ui: &egui::Ui, ncols: usize) -> f32 {
    let t = &ui.visuals().table;
    table_gaps_for(t.cell_margin.sum().x, t.column_stroke.width, ncols)
}

/// Phone data-column widths at the default 14 pt font; scaled with `fs` so
/// labels like "1.86 GB" and the "Seeds" header stay readable at larger fonts.
/// Size: 78 pt at 14 pt leaves room for "1.86 GB" (~48 pt), 8 pt cell margins
/// and the 10 pt cell pad (scaled to ~89 pt at 16 pt). Seeds fits "Seeds" + the
/// sort arrow at 14 pt (74 - 8 pt cell margins = 66: 10 pad + ~38 text + 8 gap
/// + 10 arrow).
const PHONE_SIZE_W: f32 = 78.0;
const PHONE_SEEDS_W: f32 = 74.0;

/// Default (never-dragged) results column width scaled with the font size: the
/// cell text grows with `font_size`, so the default widths follow or values
/// like "23.23 GB" clip at larger fonts. User-dragged widths are kept as
/// stored (explicit preference) and only clamped to the drag floor.
fn default_col_width(base: f32, min: f32, fs: f32) -> f32 {
    (base.max(min) * (fs / REF_FONT_SIZE).max(1.0)).round()
}

/// Give back the extra room `font_size` added to default column widths when the
/// window cannot hold them: only the scaled part (width - base) of unstored
/// columns yields, proportionally, so a narrow desktop window does not start
/// scrolling and clipping Actions just because the font is larger. Stored
/// (user-dragged) widths are never touched.
fn shrink_scaled_extras(widths: &mut [f32], bases: &[f32], stored: &[bool], over: f32) {
    let total_extra: f32 = widths
        .iter()
        .zip(bases)
        .zip(stored)
        .filter(|(_, stored)| !**stored)
        .map(|((w, b), _)| (*w - *b).max(0.0))
        .sum();
    if total_extra <= 0.0 || over <= 0.0 {
        return;
    }
    let k = ((total_extra - over) / total_extra).clamp(0.0, 1.0);
    for ((w, b), stored) in widths.iter_mut().zip(bases).zip(stored) {
        if !stored {
            *w = *b + (*w - *b).max(0.0) * k;
        }
    }
}

/// Minimum readable width per column when a narrow window compresses the table.
/// Size and Seeds keep room for their headers/values (they ellipsized at
/// 850 px before); the other columns keep their header/value room at the 14 pt
/// baseline and shrink proportionally when the font is too large for the
/// window. Columns ellipsize with a tooltip, never starving Size/Seeds.
fn column_floor(c: TableCol, fs: f32) -> f32 {
    let scale = (fs / REF_FONT_SIZE).max(1.0);
    let base = match c {
        // Size is monospace: "1.86 GB" is 56.9 pt at 13.5 px plus 10 pad and
        // 8 margins — 74 left it ~0.1 pt short and clipped to "1.86 …".
        TableCol::Size => 78.0,
        TableCol::Seeds => 74.0,
        TableCol::Name => 40.0,
        TableCol::Tracker => 56.0,
        TableCol::Leech => 52.0,
        TableCol::Ratio => 52.0,
        TableCol::Health => 64.0,
        TableCol::Date => 100.0,
    };
    (base * scale).round().max(24.0)
}

/// Floors for a desktop shrink that always fit `budget`: Size/Seeds keep their
/// content width and Actions its floor; the rest give up room in proportion if
/// the font is too large for the window.
fn desktop_floors(cols: &[TableCol], fs: f32, budget: f32) -> Vec<f32> {
    let mut floors: Vec<f32> = cols.iter().map(|c| column_floor(*c, fs)).collect();
    floors.push(ACTION_COL_W_MIN);
    let critical = |c: &TableCol| matches!(c, TableCol::Size | TableCol::Seeds);
    let crit_sum: f32 = cols
        .iter()
        .zip(&floors)
        .filter(|(c, _)| critical(c))
        .map(|(_, f)| *f)
        .sum::<f32>()
        + ACTION_COL_W_MIN;
    let avail_rest = (budget - crit_sum).max(0.0);
    let rest_sum: f32 = cols
        .iter()
        .zip(&floors)
        .filter(|(c, _)| !critical(c))
        .map(|(_, f)| *f)
        .sum();
    if rest_sum > avail_rest && rest_sum > 0.0 {
        let k = avail_rest / rest_sum;
        for (c, f) in cols.iter().zip(floors.iter_mut()) {
            if !critical(c) {
                *f *= k;
            }
        }
    }
    floors
}

/// Grow data columns proportionally so the row fills `stretch_budget`;
/// Actions keeps its fixed width. No-op when there is no slack.
fn stretch_to_fill(widths: &mut [f32], action_w: f32, stretch_budget: f32) {
    let data: f32 = widths.iter().sum();
    let target = stretch_budget - action_w;
    if data <= 0.0 || target <= data {
        return;
    }
    let k = target / data;
    for w in widths {
        *w *= k;
    }
}

/// Shrink widths toward `floors` in proportion to each column's slack so the
/// total drops by `over`. Never goes below a floor; callers only use it when
/// the floors (plus gaps) still fit the viewport, so no horizontal scroll is
/// ever needed.
fn shrink_to_floors(widths: &mut [f32], floors: &[f32], over: f32) {
    let slack: f32 = widths
        .iter()
        .zip(floors)
        .map(|(w, f)| (*w - *f).max(0.0))
        .sum();
    if slack <= 0.0 || over <= 0.0 {
        return;
    }
    let k = ((slack - over) / slack).clamp(0.0, 1.0);
    for (w, f) in widths.iter_mut().zip(floors) {
        if *w > *f {
            *w = *f + (*w - *f) * k;
        }
    }
}

/// Default UI font size; column default widths are defined at this size and
/// scale linearly with `font_size`.
pub(crate) const REF_FONT_SIZE: f32 = 14.0;

/// Width the action column gets at phone width. It gives up its own width
/// before the data columns do: below ~326 pt three 32 pt buttons plus Name's
/// floor no longer fit, and a clipped Actions header reads as a bug while a
/// slightly tight icon row does not.
fn phone_action_w(avail: f32, fs: f32) -> f32 {
    let scale = (fs / REF_FONT_SIZE).max(1.0);
    let data = (PHONE_SIZE_W + PHONE_SEEDS_W) * scale + COL_MIN_W; // size + seeds + Name's floor
    // ponytail: the 48 pt floor only engages below a ~262 pt window, and under
    // that the four widths exceed `avail` by up to 2 pt — the table clips
    // instead of scrolling (phone width has no horizontal bar). Unreachable
    // today: min_inner_size is 360x520 in lib.rs and the narrowest phone is
    // 320 pt. If a ~260 pt target ever appears, drop a column there rather than
    // lowering this floor.
    ACTION_COL_W_PHONE.min((avail - data).max(48.0))
}

/// Widths for the three columns the phone layout keeps — `(name, size, seeds)` —
/// fitted to `avail` so the table cannot come out wider than the scroll area: a
/// wider table brings back the horizontal bar and clips every title.
///
/// Every width is at least [`COL_MIN_W`], because `Column::exact` under a
/// column's `at_least` makes egui_extras panic (`min > max`) — which is exactly
/// how the first attempt at this crashed at 412 pt.
fn phone_col_widths(avail: f32, action_w: f32, fs: f32) -> (f32, f32, f32) {
    let scale = (fs / REF_FONT_SIZE).max(1.0);
    let mut size_w = (PHONE_SIZE_W * scale).round();
    let mut seeds_w = (PHONE_SEEDS_W * scale).round();
    // Narrow window at a large font: shrink the scaled data columns together
    // rather than push Name under its floor or overflow the scroll area.
    let room = (avail - action_w - COL_MIN_W).max(0.0);
    if size_w + seeds_w > room && size_w + seeds_w > 0.0 {
        let k = room / (size_w + seeds_w);
        size_w *= k;
        seeds_w *= k;
    }
    let name_w = (avail - size_w - seeds_w - action_w).max(COL_MIN_W);
    (name_w, size_w, seeds_w)
}

impl App {
    pub(crate) fn draw_results_table(
        &mut self,
        ui: &mut egui::Ui,
        page_s: &[TorrentResult],
        base: usize,
    ) {
        let mut actions: Vec<(usize, &'static str)> = vec![];
        let pal = self.pal.clone();
        let s_col = self.search.s_col.clone();
        let s_dir = self.search.s_dir.clone();
        let rh = self.cfg.row_height;
        let fsz = self.cfg.font_size;
        let sel = self.ui.selected;
        let det_open = self.ui.detail_open;
        // Use visual tokens for animation easing
        let tokens = self.tokens;
        // Table content fade (page turns, filter/sort changes) — ease-out
        let table_fade = (tokens.easing)(self.ui.table_anim);

        let mut new_sort: Option<(SortCol, bool)> = None;

        // A 412 pt window cannot hold the stored column set: the table would be
        // Name plus a horizontal scrollbar, every title cut off. Keep the three
        // that answer "what is it, how big, how alive" and let Name take the rest.
        let phone = crate::ui::narrow(ui.available_width());
        let viewport_w = ui.available_width();
        let compact = !phone && viewport_w < RESULTS_COMPACT_W;
        let scroll_bar_w = ui.spacing().scroll.bar_inner_margin
            + ui.spacing().scroll.bar_outer_margin
            + ui.spacing().scroll.bar_width;
        // The phone fit must use the SAME budget the table is later sized to
        // (`viewport - bar - HSCROLL_ROOM - gaps`). Fitting to `viewport - bar`
        // made `base_w` win the `max` below, so the columns were 20 pt wider than
        // the scroll area and the Actions header clipped to "Action:" at 412 pt.
        // Phone keeps Name, Size, Seeds + Actions = 4 columns, so its gaps are
        // subtracted here too — the table adds them on top of the widths.
        let phone_budget =
            (table_width_budget(viewport_w, scroll_bar_w) - table_gaps(ui, 4)).max(1.0);
        let mut action_w = if phone {
            phone_action_w(phone_budget, fsz)
        } else {
            ACTION_COL_W
        };

        // Visible columns in user-configured order
        let cols: Vec<TableCol> = self
            .cfg
            .columns
            .iter()
            .filter_map(|k| TableCol::from_name(&k.name).map(|c| (c, k.shown)))
            .filter(|(c, shown)| {
                if phone || compact {
                    matches!(c, TableCol::Name | TableCol::Size | TableCol::Seeds)
                } else {
                    matches!(c, TableCol::Name | TableCol::Seeds) || *shown
                }
            })
            .map(|(c, _)| c)
            .collect();

        // egui_extras' table always sums to the width it is given and its own
        // scroll area is `ScrollArea::new([false, vscroll])` — no horizontal
        // scroll. The widths therefore live HERE (`UiState::col_w`), the table is
        // built from them with `Column::exact`, and a wrapping ScrollArea scrolls
        // whatever does not fit. That is what makes a drag change one column and
        // nothing else: egui_extras' own handles would squeeze the remainder.
        // The font size is part of the signature: never-dragged default widths
        // scale with it, so a font change has to rebuild `col_w`.
        let sig = cols.iter().fold(fsz.to_bits() as u64, |h, c| {
            h.wrapping_mul(31).wrapping_add(*c as u64 + 1)
        });
        if self.ui.col_w_sig != Some(sig) || self.ui.col_w.len() != cols.len() {
            // Never below the floor: egui_extras builds a `min..=max` range from
            // exact+at_least and panics when a column's seed width is under it.
            // Per-column, stored in that column's entry in `cfg.columns`: a
            // hidden or reordered column keeps its width, and a column never
            // dragged has no stored width.
            self.ui.col_w = cols
                .iter()
                .map(|c| {
                    self.cfg
                        .col_width(*c)
                        .map(|w| crate::config::clamp_col_width(c.label(), w))
                        .unwrap_or_else(|| default_col_width(c.width(), COL_MIN_W, fsz))
                })
                .collect();
            self.ui.col_w_sig = Some(sig);
            self.ui.col_drag = None;
        }
        let viewport_w = ui.available_width();
        // Fill leftover width proportionally across the data columns (Actions
        // stays fixed) so stored widths still use the whole window at
        // fullscreen; dragging a divider changes the proportions.
        let mut widths = self.ui.col_w.clone();
        if phone {
            // Stored widths are a desktop preference ("Excel-exact"); applied to
            // a 412 pt window they overflow it and clip every title, so phone
            // width fits the three columns it keeps to the viewport instead.
            let (name_w, size_w, seeds_w) = phone_col_widths(phone_budget, action_w, fsz);
            for (i, c) in cols.iter().enumerate() {
                widths[i] = match c {
                    TableCol::Name => name_w,
                    TableCol::Size => size_w,
                    TableCol::Seeds => seeds_w,
                    _ => widths[i],
                };
            }
        }
        // Stretch Name into the slack, but only up to the table's real budget:
        // the scroll-area budget minus the gap egui_extras reserves around
        // every column (cell_margin + separators, read from the live style).
        // The same subtraction applies on phone, or the columns plus gaps
        // overflow the scroll area and clip the Actions column.
        let budget = table_width_budget(viewport_w, scroll_bar_w);
        let table_extra = table_gaps(ui, cols.len() + 1); // data columns + Actions
        let stretch_budget = (budget - table_extra).max(1.0);
        let mut base_now: f32 = widths.iter().sum::<f32>() + action_w;
        // Scaled defaults give back the font's extra room (toward the 14 pt
        // baseline) before Name shrinks or the table starts scrolling.
        if !phone && base_now > stretch_budget {
            let bases: Vec<f32> = cols.iter().map(|c| c.width().max(COL_MIN_W)).collect();
            let stored: Vec<bool> = cols
                .iter()
                .map(|c| self.cfg.col_width(*c).is_some())
                .collect();
            shrink_scaled_extras(&mut widths, &bases, &stored, base_now - stretch_budget);
            base_now = widths.iter().sum::<f32>() + action_w;
        }
        // Stored widths from an old config can add up to more than the window;
        // shrink Name (down to its own readable width) before letting the table
        // scroll horizontally and clip whole columns.
        if !phone
            && base_now > stretch_budget
            && let Some(i) = cols.iter().position(|c| *c == TableCol::Name)
        {
            let min_name = cols[i].width().max(COL_MIN_W);
            let other = base_now - widths[i];
            if stretch_budget > other {
                widths[i] = (stretch_budget - other).max(min_name);
                base_now = widths.iter().sum::<f32>() + action_w;
            }
        }
        // Still wider than the window (narrow desktop, stored widths, big
        // font): shrink every data column and Actions proportionally toward
        // their floors. The floors always fit desktop widths (NARROW_W = 760),
        // so the table never needs a horizontal scrollbar.
        if !phone && base_now > stretch_budget {
            let mut wa: Vec<f32> = widths.iter().copied().chain([action_w]).collect();
            let floors = desktop_floors(&cols, fsz, stretch_budget);
            shrink_to_floors(&mut wa, &floors, base_now - stretch_budget);
            widths.copy_from_slice(&wa[..cols.len()]);
            action_w = wa[cols.len()];
        }
        if !phone {
            stretch_to_fill(&mut widths, action_w, stretch_budget);
        }
        // The horizontal bar is drawn just inside the scroll area, below the
        // table: reserve its thickness or the table fills the panel and the bar
        // is clipped away (which is exactly how it looked — no bar at all).
        // Horizontal scrollbar at the bottom of the scroll area gets clipped if the
        // table fills the panel. Give it 20px breathing room.
        let viewport_h = table_viewport_h(ui.available_height());
        // Handle band = the header row, measured from the cursor BEFORE the table
        // exists (the table's own rect extends past the scrollbar, so subtracting
        // a guessed margin from it kept landing on top of the bar).
        let header_top = ui.cursor().top();
        #[allow(unused_assignments)] // assigned inside the scroll closure, read after it
        let mut table_rect = egui::Rect::NOTHING;
        // egui_extras squeezes columns to the viewport (each column is a min..=max
        // range), so the RENDERED width is not the stored one. Dividers and grab
        // bands must sit where the columns actually landed — positioning them from
        // the stored widths put every handle in the wrong place, which is why the
        // lines looked draggable and were not. Filled by the header closure.
        let mut col_rects: Vec<egui::Rect> = Vec::with_capacity(cols.len());
        // `widths`, not the stored self.ui.col_w: on a phone the stored widths
        // are overridden above, and using them here would keep the table wider
        // than the window and bring the horizontal bar back.
        let base_w: f32 = widths.iter().sum::<f32>() + action_w;
        // Size to the scroll area, not the panel: the vertical bar takes its own
        // room out of the inner width, so a table equal to `viewport_w` came out
        // a bar-width too wide and the horizontal bar showed on every window
        // where the columns happened to fit. `base_w` wider than that is real
        // overflow and still scrolls.
        // egui_extras adds ~36 pt of its own padding/bar reserve to the width it
        // is given, so a table sized to the inner width came out wider and drew
        // the horizontal bar (measured: inner 1290.9, content 1313.0). Size it to
        // the inner width minus that reserve; `base_w` above it still scrolls.
        let table_w = base_w.max(stretch_budget);
        // The table needs a bar you can see and grab. egui's default
        // `ScrollStyle::floating()` draws a dormant 2px line in the handle colour
        // (here: the border colour) that only grows while hovered, so a table
        // wider than the window looked like it had no scrollbar at all. Solid
        // bars always allocate their 6px — HSCROLL_ROOM already reserves 20.
        let style_before = ui.spacing().scroll;
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        // Solid bars take their handle colour from `widgets.inactive.bg_fill`,
        // which this theme sets to `surface` — on the light themes that is within
        // ~1.1:1 of the panel background, so the bar is a 6px band you cannot
        // see. Use `dim` for the handle here only: the table's own widgets get
        // `surface` back at the top of the closure below.
        let inactive_before = ui.visuals().widgets.inactive.bg_fill;
        let hovered_before = ui.visuals().widgets.hovered.bg_fill;
        ui.visuals_mut().widgets.inactive.bg_fill = pal.dim;
        ui.visuals_mut().widgets.hovered.bg_fill = pal.sub;
        // Hand-formatted closure body — #[rustfmt::skip] keeps the compact
        // single-level indentation instead of rustfmt's +1 level reflow.
        #[rustfmt::skip]
        // Phone width fits the columns to the window, so a horizontal bar there
        // is pure noise (and it reappeared no matter how the reserve was
        // computed — the scroll area's own margins differ from available_width).
        let sa = if phone {
            egui::ScrollArea::vertical()
        } else {
            egui::ScrollArea::both()
        };
        let sa_out = sa
            .id_salt("results_scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                // Content keeps the normal widget fills; only the bars use `dim`.
                ui.visuals_mut().widgets.inactive.bg_fill = inactive_before;
                ui.visuals_mut().widgets.hovered.bg_fill = hovered_before;
                // Both bounds: a min_width alone leaves the table free to report a
                // narrower content rect, so the ScrollArea never saw the overflow and
                // never drew its bar. With a definite width the columns (all exact) fit
                // exactly and the scroll area measures the real width.
                ui.set_min_width(table_w);
                ui.set_max_width(table_w);
                ui.set_max_height(viewport_h);
                let mut tb = TableBuilder::new(ui)
                    .striped(false)
                    .resizable(false)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
                // The Name column is the flexible one (absorbs window slack); all
                // other data columns are fixed-width. Actions is a normal resizable
                // column — NOT remainder — because egui pins a trailing remainder
                // column to fill all leftover space, which makes its separator
                // undraggable once moved (the stuck-drag bug).
                // Actions holds up to 5 icon buttons (32px each + gaps ≈ 190px), so
                // its floor must stay high; the Name remainder shrinks to absorb
                // narrow width. egui_extras' table hardcodes hscroll OFF → columns
                // clip past the viewport, but every column is user-resizable.
                // Every column has an owned, exact width: no remainder, so nothing
                // compensates for a resize. egui_extras' own drag handles are off — this
                // file draws its own at the boundaries below the table body.
                for (i, _c) in cols.iter().enumerate() {
                    // `at_least` may not exceed `exact`, or egui_extras panics on
                    // min > max — narrow compressed columns can go under COL_MIN_W.
                    let w = widths.get(i).copied().unwrap_or(120.0);
                    tb = tb.column(Column::exact(w).at_least(COL_MIN_W.min(w)).clip(true));
                }
                // Column::at_least must not exceed Column::exact, or egui_extras panics.
                tb = tb.column(
                    Column::exact(action_w)
                        .at_least(action_w.min(ACTION_COL_W_MIN))
                        .clip(true),
                ); // Actions
                tb.header(30.0, |mut header| {
                    new_sort = self.results_header(
                        &mut header,
                        &cols,
                        &pal,
                        fsz,
                        &s_col,
                        &s_dir,
                        &mut col_rects,
                    );
                })
                .body(|mut body| {
                    self.results_rows(
                        &mut body,
                        page_s,
                        base,
                        &cols,
                        &pal,
                        rh,
                        fsz,
                        sel,
                        det_open,
                        phone,
                        &mut actions,
                    );
                });
            }); // end ScrollArea::both
        ui.spacing_mut().scroll = style_before;
        ui.visuals_mut().widgets.inactive.bg_fill = inactive_before;
        ui.visuals_mut().widgets.hovered.bg_fill = hovered_before;

        if let Some((col, same)) = new_sort {
            if same {
                self.search.s_dir = if self.search.s_dir == SortDir::Desc {
                    SortDir::Asc
                } else {
                    SortDir::Desc
                };
            } else {
                self.search.s_col = col;
                self.search.s_dir = SortDir::Desc;
            }
            self.search.page = 0;
        }

        // Process actions
        self.run_row_actions(ui, page_s, actions);

        // Column separators, drawn after the body so they sit on top of every
        // cell's click layer.
        table_rect = ui.min_rect();
        // The divider is painted full height, so the grab band must be full
        // height too — a header-only strip made every line below the header look
        // draggable and do nothing. It stops above the reserved scrollbar room:
        // a band that reached it swallowed the horizontal scrollbar's drags.
        let band_bottom = (table_rect.bottom() - HSCROLL_ROOM).max(header_top + COL_HANDLE_H);
        // The divider belongs to the list, not to the whole scroll viewport:
        // `table_rect` spans the viewport, so a rule drawn to its bottom ran on
        // past the last row into empty space. `content_size` is header + rows.
        let list_bottom = (header_top + sa_out.content_size.y).min(band_bottom);
        // egui_extras shrinks the columns to the viewport, so a pointer delta of
        // 10 px must move a stored width by 10 * (stored / rendered) or the line
        // trails the cursor. 1.0 when nothing is squeezed.
        let rendered_total: f32 = col_rects.iter().map(|r| r.width()).sum();
        let drag_scale = if rendered_total > 1.0 {
            let stored_total: f32 = widths.iter().sum();
            (stored_total / rendered_total).max(1.0)
        } else {
            1.0
        };
        let mut guide: Option<f32> = None;
        for (i, w) in widths.iter().enumerate() {
            // Right edge of the column as drawn; the stored sum is only a fallback
            // for the frame before the header reports its rects.
            let x = col_rects
                .get(i)
                .map(|r| r.right())
                .unwrap_or_else(|| table_rect.left() + widths[..=i].iter().sum::<f32>());
            let handle = egui::Rect::from_min_max(
                egui::pos2(x - COL_GRAB_W, header_top),
                egui::pos2(x + COL_GRAB_W, list_bottom),
            );
            let resp = ui.interact(
                handle,
                egui::Id::unique(("colhandle", i)),
                egui::Sense::click_and_drag(),
            );
            // No permanent grid. A full-height rule at every boundary turned the
            // table into a spreadsheet, with lines running on past the last row.
            // The divider now exists only while the pointer is on the boundary
            // (thin, `sub`) or dragging it (accent, plus the rubber band below);
            // the resize cursor is what advertises the grab when none is drawn.
            let live = resp.hovered() || resp.dragged();
            if live {
                ui.painter().vline(
                    x,
                    egui::Rangef::new(header_top, list_bottom),
                    egui::Stroke::new(
                        if resp.dragged() { 2.0 } else { 1.0 },
                        if resp.dragged() { pal.accent } else { pal.sub },
                    ),
                );
            }
            if live {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
            }
            if resp.drag_started()
                && let Some(start) = ui.input(|i| i.pointer.press_origin())
            {
                // Measure from the press point, not from where the pointer had
                // already travelled by the first drag frame: otherwise the edge
                // lands a few px behind the rubber band for the whole drag.
                self.ui.col_drag = Some((i, start.x, *w));
            }
            if resp.dragged()
                && let (Some(pos), Some((ci, start_x, start_w))) =
                    (ui.ctx().pointer_latest_pos(), self.ui.col_drag)
                && ci == i
            {
                let min_w = cols[i].width().max(COL_MIN_W);
                let w = (start_w + (pos.x - start_x) * drag_scale).clamp(min_w, COL_MAX_W);
                if let Some(slot) = self.ui.col_w.get_mut(i) {
                    *slot = w;
                }
                // The dragged edge is the rubber band: it follows the pointer,
                // and the guide below makes the grab legible when the live edge
                // sits under the cursor.
                guide = Some(pos.x);
            }
            if resp.drag_stopped() {
                self.ui.col_drag = None;
                // Persist once per drag, not per frame: `save_cfg` does a fsync +
                // rename, which is far too heavy for a 60 fps path.
                self.ui.col_w = widths.clone();
                for (c, w) in cols.iter().zip(widths.iter()) {
                    if let Some(k) = self.cfg.columns.iter_mut().find(|k| k.name == c.label()) {
                        k.width = Some(*w);
                    }
                }
                if let Err(e) = crate::config::save_cfg(&self.cfg) {
                    eprintln!("save column widths: {e}");
                }
            }
        }

        // Rubber band: a full-height accent line at the pointer, plus a grip tab
        // at the header, drawn after every divider on the foreground layer.
        if let Some(gx) = guide {
            let painter = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("col_drag_guide"),
            ));
            painter.vline(
                gx,
                egui::Rangef::new(header_top, list_bottom),
                egui::Stroke::new(2.0_f32, pal.accent),
            );
            painter.rect_filled(
                egui::Rect::from_center_size(
                    egui::pos2(gx, header_top + 15.0),
                    egui::vec2(26.0, 5.0),
                ),
                R_SM,
                pal.accent,
            );
        }

        // Clear hover when mouse leaves the table area
        if let Some(hover_pos) = ui.ctx().pointer_hover_pos() {
            if !ui.min_rect().contains(hover_pos) {
                self.ui.hovered = None;
            }
        } else {
            self.ui.hovered = None;
        }

        // Fade in the table content on page/filter/sort change (draw a
        // translucent overlay that fades out, instead of re-drawing rows
        // with opacity which would make text hard to read mid-fade).
        if table_fade < 1.0 {
            let rect = ui.min_rect();
            let a = ((1.0 - table_fade) * 120.0) as u8;
            ui.painter().rect_filled(rect, 0.0, tint(pal.surface, a));
        }
    }

    /// Column header row: label, sort arrow, click-to-sort, and the screen rect
    /// of every column (declaration order) for the divider hit-tests.
    #[allow(clippy::too_many_arguments)]
    fn results_header(
        &self,
        header: &mut egui_extras::TableRow<'_, '_>,
        cols: &[TableCol],
        pal: &Pal,
        fsz: f32,
        s_col: &SortCol,
        s_dir: &SortDir,
        col_rects: &mut Vec<egui::Rect>,
    ) -> Option<(SortCol, bool)> {
        let mut new_sort: Option<(SortCol, bool)> = None;
        // Table header helper — label + SVG sort arrow (no glyphs).
        let hdr = |ui: &mut egui::Ui, l: &str, col: &SortCol| {
            let on = s_col == col;
            let col_c = if on { pal.accent } else { pal.sub };
            ui.label(
                RichText::new(l)
                    .font(FontId::proportional(fsz))
                    .color(col_c)
                    .strong(),
            );
            if on {
                let icon = if *s_dir == SortDir::Desc {
                    SvgIcon::SortDesc
                } else {
                    SvgIcon::SortAsc
                };
                svg_icon(ui, icon, ICON_XS, pal.accent);
            }
        };
        for c in cols {
            let sortcol = match c {
                TableCol::Name => SortCol::Name,
                TableCol::Tracker => SortCol::Tracker,
                TableCol::Size => SortCol::Size,
                TableCol::Seeds => SortCol::Seeds,
                TableCol::Leech => SortCol::Leech,
                TableCol::Ratio => SortCol::Ratio,
                TableCol::Date => SortCol::Date,
                TableCol::Health => SortCol::Seeds, // non-sortable; reuse Seeds
            };
            header.col(|ui| {
                col_rects.push(ui.max_rect());
                if *c == TableCol::Health {
                    // Header padding — labels shouldn't touch the cell edge
                    ui.add_space(CELL_PAD_X);
                    ui.label(
                        RichText::new("Health")
                            .font(FontId::proportional(fsz))
                            .color(pal.sub)
                            .strong(),
                    );
                } else {
                    let hresp = ui.interact(
                        cell_rect(ui),
                        egui::Id::unique(("sort_hdr", c.label())),
                        egui::Sense::click(),
                    );
                    if super::widgets::is_numeric_col(c) {
                        // Numeric headers sit flush right like their cells; in
                        // RTL the icon is added first so it still reads
                        // "Seeds ▼" at the right edge.
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(CELL_PAD_X);
                            let on = s_col == &sortcol;
                            if on {
                                let icon = if *s_dir == SortDir::Desc {
                                    SvgIcon::SortDesc
                                } else {
                                    SvgIcon::SortAsc
                                };
                                svg_icon(ui, icon, ICON_XS, pal.accent);
                            }
                            ui.label(
                                RichText::new(c.label())
                                    .font(FontId::proportional(fsz))
                                    .color(if on { pal.accent } else { pal.sub })
                                    .strong(),
                            );
                        });
                    } else {
                        ui.add_space(CELL_PAD_X);
                        hdr(ui, c.label(), &sortcol);
                    }
                    if hresp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if hresp.clicked() {
                        new_sort = Some((sortcol.clone(), *s_col == sortcol));
                    }
                }
            });
        }
        header.col(|ui| {
            // The icon buttons in this column are right-aligned; centre the
            // header over them instead of leaving it stranded on the left.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(CELL_PAD_X);
                ui.label(
                    RichText::new("Actions")
                        .font(FontId::proportional(fsz))
                        .color(pal.sub)
                        .strong(),
                );
            });
        });
        new_sort
    }

    /// One page of result rows: hover/selection band, per-column cells, the
    /// always-visible action buttons, and the right-click menu.
    #[allow(clippy::too_many_arguments)]
    fn results_rows(
        &mut self,
        body: &mut egui_extras::TableBody<'_>,
        page_s: &[TorrentResult],
        base: usize,
        cols: &[TableCol],
        pal: &Pal,
        rh: f32,
        fsz: f32,
        sel: Option<usize>,
        det_open: bool,
        phone: bool,
        actions: &mut Vec<(usize, &'static str)>,
    ) {
        self.ui.hovered = None;
        for (i, r) in page_s.iter().enumerate() {
            let gi = base + i; // global index into the filtered results
            let is_sel = sel == Some(i);
            let seed = r.seeders.unwrap_or(0);
            let leech = r.peers.unwrap_or(0);

            let base_bg = if is_sel {
                pal.row_sel
            } else if i % 2 == 0 {
                pal.row_odd
            } else {
                pal.row_even
            };
            // Hover is derived from the pointer at paint time (not from the
            // previous frame's cell hit-tests), so the highlight is on the row
            // under the cursor in the same frame and cannot stick after the
            // pointer leaves.
            let mut bg = base_bg;

            body.row(rh, |mut row| {
                let last = cols.len(); // Actions is the trailing cell
                for (ci, c) in cols.iter().enumerate() {
                    row.col(|ui| {
                        // Row band: inset at the row's OUTER edges so the
                        // hover/selection fill lines up with the padded text
                        // instead of running to the window edge.
                        let mut fill = ui.max_rect();
                        if ci == 0 {
                            let band = fill;
                            let hovered = ui
                                .ctx()
                                .pointer_latest_pos()
                                .is_some_and(|p| p.y >= band.top() && p.y < band.top() + rh);
                            if hovered {
                                self.ui.hovered = Some(i);
                                let a = pal.row_hov.a() as f32 / 255.0;
                                bg = Color32::from_rgba_unmultiplied(
                                    (pal.row_hov.r() as f32 * a + base_bg.r() as f32 * (1.0 - a))
                                        as u8,
                                    (pal.row_hov.g() as f32 * a + base_bg.g() as f32 * (1.0 - a))
                                        as u8,
                                    (pal.row_hov.b() as f32 * a + base_bg.b() as f32 * (1.0 - a))
                                        as u8,
                                    255,
                                );
                            }
                        }
                        if ci == 0 {
                            fill.min.x += CELL_PAD_X;
                        }
                        if ci == last {
                            fill.max.x -= CELL_PAD_X;
                        }
                        ui.painter().rect_filled(fill, 0.0, bg);
                        if ci == 0 && is_sel {
                            // 2px accent bar in the gutter marking the row.
                            let cell = ui.max_rect();
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(
                                    egui::pos2(cell.left() + SP2, cell.top() + SP1),
                                    egui::vec2(2.0, cell.height() - SP2),
                                ),
                                1.0,
                                pal.accent,
                            );
                        }
                        ui.add_space(CELL_PAD_X);
                        match c {
                            TableCol::Name => {
                                // Full-cell click layer — clicking ANYWHERE
                                // in the Name cell (not just the text)
                                // selects the row. Double-click opens magnet.
                                let cell_id = egui::Id::unique(("namecell", gi));
                                let cell_resp =
                                    ui.interact(cell_rect(ui), cell_id, egui::Sense::click());
                                // The title cell is the row's primary hit area, so
                                // the right-click menu lives here.
                                let fav = self.is_fav(&r.title);
                                attach_row_menu(&cell_resp, i, r, fav, actions);
                                if cell_resp.double_clicked() {
                                    if let Some(m) = r.magnet_uri.as_deref() {
                                        if is_magnet(m) {
                                            let _ = safe_open(m);
                                            self.toast(
                                                "Opening in torrent client…",
                                                self.pal.accent,
                                            );
                                        } else {
                                            self.toast("Invalid magnet link", self.pal.yellow);
                                        }
                                    } else {
                                        self.toast("No magnet link", self.pal.yellow);
                                    }
                                } else if cell_resp.clicked() {
                                    if self.ui.sel_mode {
                                        if !self.ui.sel_set.insert(gi) {
                                            self.ui.sel_set.remove(&gi);
                                        }
                                    } else {
                                        actions.push((i, "select"));
                                    }
                                }
                                if cell_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                // Draw the content (non-interactive label)
                                ui.horizontal(|ui| {
                                    if self.ui.sel_mode {
                                        let checked = self.ui.sel_set.contains(&gi);
                                        if v_checkbox(ui, checked, "", self.pal.accent).clicked() {
                                            if checked {
                                                self.ui.sel_set.remove(&gi);
                                            } else {
                                                self.ui.sel_set.insert(gi);
                                            }
                                        }
                                        ui.add_space(SP2);
                                    }
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&r.title)
                                                .font(FontId::proportional(fsz))
                                                .color(if is_sel { pal.accent } else { pal.text }),
                                        )
                                        .truncate(),
                                    );
                                });
                                if rh >= 40.0 {
                                    let cat = r.category_desc.as_deref().unwrap_or("Other");
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(cat)
                                                // Category sub-label: fs - 2.5 put it
                                                // at 11.5 px at the default size, the
                                                // smallest text on the screen for a
                                                // value people actually read.
                                                .font(FontId::proportional(fsz - 1.5))
                                                .color(cat_col(cat)),
                                        )
                                        .truncate(),
                                    );
                                }
                            }
                            TableCol::Tracker
                            | TableCol::Size
                            | TableCol::Seeds
                            | TableCol::Leech
                            | TableCol::Ratio
                            | TableCol::Health
                            | TableCol::Date => {
                                // Full-cell click layer FIRST (covers the whole
                                // cell rect), THEN draw the label as non-interactive
                                // content. If drawn first, the label shrinks
                                // ui.max_rect() and clicks on the text miss.
                                let cell_id = egui::Id::unique(("rowcell", gi, c.label()));
                                let cell_resp =
                                    ui.interact(cell_rect(ui), cell_id, egui::Sense::click());
                                if cell_resp.clicked() && !self.ui.sel_mode {
                                    actions.push((i, "select"));
                                }
                                if cell_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                // Same right-click menu as the title cell — this
                                // cell already owns the full cell rect, so no
                                // extra hit-test layer is needed.
                                attach_row_menu(&cell_resp, i, r, self.is_fav(&r.title), actions);
                                draw_cell_content(ui, c, r, seed, leech, fsz, pal);
                            }
                        }
                    });
                }
                // Actions — fixed (always-visible) icon buttons, right-aligned.
                row.col(|ui| {
                    let mut fill = ui.max_rect();
                    fill.max.x -= CELL_PAD_X;
                    ui.painter().rect_filled(fill, 0.0, bg);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Breathing room so icons never touch the cell edge
                        ui.add_space(CELL_PAD_X);
                        ui.spacing_mut().item_spacing.x = SP3;
                        let has_mag = r.magnet_uri.as_deref().map(is_magnet).unwrap_or(false);
                        let has_link = r.link.is_some();
                        // Every slot is always rendered (disabled + dimmed when
                        // the row lacks that link) so buttons line up in the same
                        // columns on every row instead of ragged right-aligned sets.
                        let enabled_btn = |ui: &mut egui::Ui,
                                           on: bool,
                                           icon: SvgIcon,
                                           tip: &str,
                                           color: Color32|
                         -> bool {
                            ui.add_enabled_ui(on, |ui| svg_btn(ui, icon, tip, color))
                                .inner
                        };
                        if enabled_btn(
                            ui,
                            has_mag,
                            SvgIcon::Magnet,
                            "Open in torrent client",
                            pal.accent,
                        ) {
                            actions.push((i, "mag"));
                        }
                        if !phone
                            && enabled_btn(ui, has_mag, SvgIcon::Copy, "Copy magnet link", pal.sub)
                        {
                            actions.push((i, "copy"));
                        }
                        if enabled_btn(
                            ui,
                            has_link,
                            SvgIcon::Download,
                            "Download .torrent",
                            pal.green,
                        ) {
                            actions.push((i, "dl"));
                        }
                        let saved = self.is_fav(&r.title);
                        if enabled_btn(
                            ui,
                            true,
                            if saved {
                                SvgIcon::StarFilled
                            } else {
                                SvgIcon::Star
                            },
                            if saved {
                                "Remove from Favorites (F)"
                            } else {
                                "Add to Favorites (F)"
                            },
                            pal.yellow,
                        ) {
                            actions.push((i, "fav"));
                        }
                        if !phone
                            && enabled_btn(
                                ui,
                                true,
                                SvgIcon::Info,
                                "Detail panel (D)",
                                if is_sel && det_open {
                                    pal.accent
                                } else {
                                    pal.sub
                                },
                            )
                        {
                            actions.push((i, "info"));
                        }
                        let cell_id = egui::Id::unique(("rowhov", gi));
                        let _hover_resp = ui.interact(ui.max_rect(), cell_id, egui::Sense::hover());
                    });
                });
                // Right-click anywhere on the row: the actions are queued for
                // the shared handler below, so the menu needs no state of its own.
            });
        }
    }

    /// Apply the row actions queued while the table was built. Kept out of the
    /// table closure so no handler runs while the table still holds its borrow.
    fn run_row_actions(
        &mut self,
        ui: &egui::Ui,
        page_s: &[TorrentResult],
        actions: Vec<(usize, &'static str)>,
    ) {
        for (i, action) in actions {
            if action == "hover" {
                continue;
            } // already handled
            if let Some(r) = page_s.get(i).cloned() {
                match action {
                    "select" => {
                        if self.ui.selected == Some(i) && self.ui.detail_open {
                            self.close_detail();
                        } else {
                            self.ui.selected = Some(i);
                            self.ui.detail_open = true;
                        }
                    }
                    "mag" => {
                        if let Some(m) = &r.magnet_uri {
                            let _ = safe_open(m);
                            self.toast("Opening magnet…", self.pal.accent);
                        }
                    }
                    "qb" => {
                        if let Some(m) = r.magnet_uri.clone() {
                            self.send_magnet_to_qbt(&m);
                        }
                    }
                    "copy" => {
                        if let Some(m) = &r.magnet_uri {
                            ui.ctx().copy_text(m.clone());
                            self.toast("Magnet copied", self.pal.green);
                        }
                    }
                    "name" => {
                        ui.ctx().copy_text(r.title.clone());
                        self.toast("Name copied", self.pal.green);
                    }
                    "play" => {
                        if let Some(m) = &r.magnet_uri {
                            match crate::player::start_play(
                                &self.cfg,
                                m,
                                r.link.as_deref(),
                                &self.cfg.player,
                                None,
                            ) {
                                Ok(()) => self.toast("Starting stream…", self.pal.accent),
                                Err(e) => self.toast(&e, self.pal.red),
                            }
                        }
                    }
                    "pick" => {
                        if let Some(m) = r.magnet_uri.clone() {
                            // The listing can take 30 s, and its progress line
                            // lives in the detail panel — open it, otherwise the
                            // menu item looks like it did nothing.
                            self.ui.selected = Some(i);
                            self.ui.detail_open = true;
                            self.pick_files(&r.title, &m, r.link.as_deref(), true);
                        }
                    }
                    "dl" => {
                        if let Some(l) = &r.link {
                            let _ = safe_open(l);
                            self.toast("Downloading…", self.pal.green);
                        }
                    }
                    "fav" => {
                        // The button's tooltip promises a toggle: a filled star
                        // means the row is saved, so clicking it removes.
                        if self.is_fav(&r.title) {
                            self.cfg.favorites.retain(|f| f.title != r.title);
                            let _ = save_cfg(&self.cfg);
                            self.toast("Removed from Favorites", self.pal.sub);
                        } else {
                            self.add_fav(&r);
                        }
                    }
                    "info" => {
                        // Idempotent open: clicking Info always opens the detail
                        // panel for this row. (The row's own click may have already
                        // set selected+detail_open — don't toggle it closed here,
                        // or the button would flash-open/close in the same frame.)
                        self.ui.selected = Some(i);
                        self.ui.detail_open = true;
                    }
                    "web" => {
                        if let Some(d) = &r.details {
                            let _ = safe_open(d);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // ─── Idle / welcome ────────────────────────────────────────────────────
}

/// Right-click menu for one result. Pushes into the deferred action queue so the
/// handlers (selection, copy, favourites, playback) stay in one place.
fn attach_row_menu(
    resp: &egui::Response,
    i: usize,
    r: &TorrentResult,
    is_fav: bool,
    actions: &mut Vec<(usize, &'static str)>,
) {
    resp.context_menu(|ui| {
        let mut item = |ui: &mut egui::Ui, label: &str, act: &'static str| {
            if ui.button(label).clicked() {
                actions.push((i, act));
                ui.close();
            }
        };
        item(ui, "Play (largest file)", "play");
        item(ui, "Choose episode / file…", "pick");
        ui.separator();
        item(ui, "Open details", "info");
        item(
            ui,
            if is_fav {
                "Remove from Favorites"
            } else {
                "Add to Favorites"
            },
            "fav",
        );
        ui.separator();
        item(ui, "Copy magnet link", "copy");
        item(ui, "Copy name", "name");
        if r.link.is_some() {
            item(ui, "Download .torrent", "dl");
        }
        if r.magnet_uri.is_some() && r.magnet_uri.as_deref().is_some_and(is_magnet) {
            item(ui, "Send to qBittorrent", "qb");
        }
        if r.magnet_uri.is_some() {
            item(ui, "Open magnet in browser", "mag");
        }
    });
}

#[cfg(test)]
mod viewport_tests {
    use super::*;

    /// The phone column set must fit the window — a single pixel of overflow
    /// brings back the horizontal bar (measured at 412 pt) — and no column may
    /// sit under the minimum, because that panics inside egui_extras.
    ///
    /// `avail` here is the TABLE's budget, not the panel width: the fit has to
    /// come in under the same number `table_w` is sized to, or `base_w` wins the
    /// `max` and the columns overflow the scroll area — which is how `Actions`
    /// clipped to `Action:` at 412 pt. Feeding the raw panel width in passes
    /// this test while the app still overflows, so the budget is computed by the
    /// same helper the draw path uses.
    #[test]
    fn phone_columns_fit_the_window_and_respect_the_minimum() {
        for fs in [14.0f32, 16.0, 18.0] {
            for panel_w in [320.0, 372.0, 426.0, 435.0, 456.0, 535.0, 612.0, 800.0] {
                let scroll_bar_w = 12.0; // solid bars: 4 + 0 + 6, plus outer margin
                let avail = table_width_budget(panel_w, scroll_bar_w);
                assert!(avail <= panel_w, "budget {avail} exceeds panel {panel_w}");
                // Phone keeps Name, Size, Seeds + Actions = 4 columns; egui_extras
                // adds the table style's cell margins on top of the column widths.
                let gaps = table_gaps_for(8.0, 0.0, 4);
                let phone_avail = (avail - gaps).max(1.0);
                let action = phone_action_w(phone_avail, fs);
                let (name, size, seeds) = phone_col_widths(phone_avail, action, fs);
                // Default font on a real phone window: Seeds must hold the full
                // header ("Seeds" + sort arrow + padding); the 320 pt stress case
                // below is narrower than any real window and shrinks both.
                if fs <= 14.0 && panel_w >= 360.0 {
                    assert!(seeds >= 74.0, "seeds header truncates: {seeds}");
                }
                assert!(name >= COL_MIN_W, "name {name} at {phone_avail} fs {fs}");
                assert!(size >= COL_MIN_W && seeds >= COL_MIN_W, "at {phone_avail}");
                assert!(action >= 48.0, "action {action} at {phone_avail}");
                assert!(
                    name + size + seeds + action <= phone_avail + 0.01,
                    "columns overflow {phone_avail} at fs {fs}: {}",
                    name + size + seeds + action
                );
                // And the width the table is actually given, plus its gaps, never
                // exceeds the budget it was fitted to.
                let base_w = name + size + seeds + action;
                let table_w = base_w.max(phone_avail);
                assert!(
                    table_w + gaps <= avail + 0.01,
                    "table {table_w} + {gaps} over budget {avail}"
                );
                // The non-tautological half: the columns, the gaps AND both reserves
                // have to fit the PANEL. Forgetting the gaps leaves the table wider
                // than the scroll area, which is the Actions-clipped defect.
                assert!(
                    base_w + gaps + scroll_bar_w + HSCROLL_ROOM <= panel_w + 0.01,
                    "columns {} + gaps {gaps} + reserves {} exceed panel {panel_w}",
                    base_w,
                    scroll_bar_w + HSCROLL_ROOM
                );
            }
        }
    }

    #[test]
    fn scaled_defaults_give_back_font_extra_before_overflow() {
        let bases = [295.0, 84.0, 72.0];
        let stored = [false, true, false];
        // Extras: 84 (Name) + 0 (stored) + 21 = 105. Remove 40 -> 65 left.
        let mut widths = vec![379.0, 108.0, 93.0];
        shrink_scaled_extras(&mut widths, &bases, &stored, 40.0);
        assert_eq!(widths[1], 108.0, "stored width must not change");
        let extra_after = (widths[0] - 295.0) + (widths[2] - 72.0);
        assert!((extra_after - 65.0).abs() < 0.01, "{extra_after}");
        // More over-budget than extra: every unstored column drops to baseline.
        let mut w2 = vec![379.0, 108.0, 93.0];
        shrink_scaled_extras(&mut w2, &bases, &stored, 200.0);
        assert_eq!(w2, vec![295.0, 108.0, 72.0]);
    }

    #[test]
    fn action_column_fits_all_five_buttons_with_padding() {
        let needed = 5.0 * 32.0 + 4.0 * crate::ui::SP3 + crate::ui::CELL_PAD_X;
        let wide = std::hint::black_box(ACTION_COL_W);
        let min = std::hint::black_box(ACTION_COL_W_MIN);
        assert!(wide >= needed, "wide {wide} < {needed}");
        assert!(min >= needed, "min {min} < {needed}");
        assert!(wide >= min);
    }

    #[test]
    fn fullscreen_stretches_stored_widths_to_fill() {
        // 1920 px window with the user's stored widths (font 16): the row used
        // to stop at ~1045 pt, leaving a third of the screen empty.
        let mut widths = vec![295.0, 84.0, 72.0, 96.0, 72.0, 120.0, 116.0];
        stretch_to_fill(&mut widths, 190.0, 1647.8);
        let total: f32 = widths.iter().sum::<f32>() + 190.0;
        assert!((total - 1647.8).abs() < 0.01, "{total}");
        // Proportions survive: Name stays the widest, every column grows.
        assert!(widths[0] > 500.0 && widths[0] / widths[1] > 2.5);
        // No-op when it already fits.
        let mut exact = vec![295.0, 84.0];
        stretch_to_fill(&mut exact, 190.0, 400.0);
        assert_eq!(exact, vec![295.0, 84.0]);
    }

    #[test]
    fn compact_desktop_columns_fit_the_window() {
        // Four columns (Name, Size, Seeds + Actions) at every compact width and
        // font: default scaled widths either fit or give back their extra room.
        let bases = [295.0, 96.0, 84.0];
        for vw in [760.0, 850.0, 950.0] {
            for fs in [14.0f32, 16.0, 18.0] {
                let budget = table_width_budget(vw, 14.0);
                let gaps = table_gaps_for(8.0, 0.0, 4);
                let stretch = (budget - gaps).max(1.0);
                let mut widths: Vec<f32> = bases
                    .iter()
                    .map(|b| default_col_width(*b, COL_MIN_W, fs))
                    .collect();
                widths.push(190.0);
                let base_now: f32 = widths.iter().sum();
                if base_now > stretch {
                    let floors = [295.0, 96.0, 84.0];
                    let stored = [false, false, false];
                    shrink_scaled_extras(&mut widths[..3], &floors, &stored, base_now - stretch);
                }
                let total: f32 = widths.iter().sum();
                assert!(
                    total <= stretch + 0.01,
                    "vw {vw} fs {fs}: {total} > {stretch}"
                );
                // Name keeps at least its readable default width unless the
                // window is at the very edge of the compact range.
                assert!(widths[0] >= 295.0 || vw <= 760.0, "Name {}", widths[0]);
            }
        }
    }

    #[test]
    fn narrow_desktop_keeps_size_and_seeds_readable() {
        // 850 px window (~773 pt): stretch budget 666.7 pt after gaps.
        let cols = [
            TableCol::Name,
            TableCol::Tracker,
            TableCol::Size,
            TableCol::Seeds,
            TableCol::Leech,
            TableCol::Ratio,
            TableCol::Health,
            TableCol::Date,
        ];
        for fs in [14.0f32, 16.0, 18.0] {
            let bases = [295.0, 104.0, 96.0, 84.0, 72.0, 72.0, 72.0, 116.0];
            let mut wa: Vec<f32> = bases
                .iter()
                .map(|b| default_col_width(*b, COL_MIN_W, fs))
                .collect();
            wa.push(190.0);
            let floors = desktop_floors(&cols, fs, 666.7);
            assert!(
                floors.iter().sum::<f32>() <= 666.7 + 0.01,
                "floors {floors:?}"
            );
            let over = wa.iter().sum::<f32>() - 666.7;
            shrink_to_floors(&mut wa, &floors, over);
            assert!((wa.iter().sum::<f32>() - 666.7).abs() < 0.01);
            // Size and Seeds keep their readable floor; Name et al. absorb the cut.
            let size_need = (78.0 * (fs / 14.0)).round();
            let seeds_need = (74.0 * (fs / 14.0)).round();
            assert!(wa[2] >= size_need, "Size {} fs {fs}", wa[2]);
            assert!(wa[3] >= seeds_need, "Seeds {} fs {fs}", wa[3]);
        }
    }

    #[test]
    fn desktop_columns_shrink_to_fit_before_scrolling() {
        // 1084 px window (~985 pt viewport): stretch budget is 879.5 pt after
        // gaps; fresh 14 pt defaults sum to 911 + 210 action = 1121.
        let widths = [295.0, 104.0, 96.0, 84.0, 72.0, 72.0, 72.0, 116.0];
        let mut wa: Vec<f32> = widths.iter().copied().chain([ACTION_COL_W]).collect();
        let mut floors = vec![COL_MIN_W; widths.len()];
        floors.push(ACTION_COL_W_MIN);
        let over = 1121.0 - 879.5;
        shrink_to_floors(&mut wa, &floors, over);
        let total: f32 = wa.iter().sum();
        assert!((total - 879.5).abs() < 0.01, "{total}");
        for (w, f) in wa.iter().zip(&floors) {
            assert!(*w >= *f - 0.001, "{w} < {f}");
        }
        // Floors fit at the compact/desktop threshold (950 pt); below that the
        // table switches to the 4-column compact layout.
        assert!(floors.iter().sum::<f32>() <= 950.0 - 14.0 - 20.0 - 72.0);
    }

    #[test]
    fn desktop_default_columns_scale_with_font_size() {
        assert_eq!(default_col_width(96.0, COL_MIN_W, 14.0), 96.0);
        // 16 pt: Size 96 -> 110, Name 295 -> 337 ("23.23 GB" no longer clips).
        assert_eq!(default_col_width(96.0, COL_MIN_W, 16.0), 110.0);
        assert_eq!(default_col_width(295.0, COL_MIN_W, 16.0), 337.0);
        // Smaller fonts keep the baseline default (never below it).
        assert_eq!(default_col_width(96.0, COL_MIN_W, 12.0), 96.0);
    }

    #[test]
    fn phone_columns_scale_with_the_font_size() {
        // 14 pt baseline keeps the constants.
        let (_, size14, seeds14) = phone_col_widths(490.0, phone_action_w(490.0, 14.0), 14.0);
        assert_eq!((size14, seeds14), (78.0, 74.0));
        // 16 pt grows both: Size ~89 pt (> 73 pt needed for "1.86 GB" + padding),
        // Seeds ~85 pt (> 68 pt needed for header + arrow).
        let (_, size16, seeds16) = phone_col_widths(490.0, phone_action_w(490.0, 16.0), 16.0);
        assert!(size16 >= 88.0, "size at 16pt: {size16}");
        assert!(seeds16 >= 84.0, "seeds at 16pt: {seeds16}");
    }

    #[test]
    fn table_gaps_follow_the_table_style_not_item_spacing() {
        // egui's default table style: 4pt margin each side (8 per column), no
        // separator stroke. 9 columns -> 72, the number measured in the bug.
        assert_eq!(table_gaps_for(8.0, 0.0, 9), 72.0);
        // A wider cell margin grows the reserve instead of clipping.
        assert_eq!(table_gaps_for(12.0, 0.0, 9), 108.0);
        // Separators count between columns only (n - 1).
        assert_eq!(table_gaps_for(8.0, 1.0, 3), 24.0 + 2.0);
        assert_eq!(table_gaps_for(8.0, 1.0, 1), 8.0);
        assert_eq!(table_gaps_for(8.0, 1.0, 0), 0.0);
    }

    /// A short window (detail panel open) must not produce a negative height:
    /// that is what panicked in egui's layout pass.
    #[test]
    fn a_short_window_cannot_produce_a_negative_table_height() {
        assert_eq!(table_viewport_h(0.0), 1.0);
        assert_eq!(table_viewport_h(10.0), 1.0);
        assert_eq!(table_viewport_h(HSCROLL_ROOM), 1.0);
        assert!(table_viewport_h(500.0) > 400.0);
    }
}
