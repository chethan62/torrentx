//! Downloads tab: the live qBittorrent torrent list.

use super::*;

use crate::app::{App, DlSort, DownloadAct, DownloadMsg, PendingRemove};
use crate::qbittorrent::Qbt;
use std::time::{Duration, Instant};

/// How often the visible Downloads tab polls qBittorrent.
const DOWNLOAD_REFRESH: Duration = Duration::from_secs(5);

/// qBittorrent's ETA sentinel: 8640000 seconds means "no estimate / infinite".
pub(crate) fn eta_label(eta: i64) -> String {
    if eta <= 0 {
        "—".into()
    } else if eta >= 86_400 * 100 {
        "∞".into()
    } else {
        let h = eta / 3600;
        let m = (eta % 3600) / 60;
        let s = eta % 60;
        if h > 0 {
            format!("{h}h {m:02}m")
        } else if m > 0 {
            format!("{m}m {s:02}s")
        } else {
            format!("{s}s")
        }
    }
}

/// Human label for qBittorrent's `state` enum.
pub(crate) fn state_label(state: &str) -> &str {
    match state {
        "downloading" | "forcedDL" => "Downloading",
        "stalledDL" => "Stalled",
        "metaDL" | "forcedMetaDL" => "Metadata",
        "uploading" | "forcedUP" => "Seeding",
        "stalledUP" => "Stalled ↑",
        "pausedDL" | "pausedUP" | "stoppedDL" | "stoppedUP" | "checkingResumeData" => "Paused",
        "queuedDL" | "queuedUP" | "queuedForChecking" => "Queued",
        "checkingDL" | "checkingUP" => "Checking",
        "allocating" => "Allocating",
        "moving" => "Moving",
        "error" | "missingFiles" => "Error",
        "unknown" => "Unknown",
        other => other,
    }
}

fn state_color(state: &str, pal: &Pal) -> Color32 {
    match state {
        "uploading" | "forcedUP" | "stalledUP" => pal.green,
        "error" | "missingFiles" => pal.red,
        "pausedDL" | "pausedUP" | "stoppedDL" | "stoppedUP" | "queuedDL" | "queuedUP"
        | "queuedForChecking" | "checkingDL" | "checkingUP" | "checkingResumeData" => pal.dim,
        _ => pal.accent,
    }
}

/// Paused/stopped states show a Resume button; everything else shows Pause.
pub(crate) fn is_paused(state: &str) -> bool {
    matches!(state, "pausedDL" | "pausedUP" | "stoppedDL" | "stoppedUP")
}

/// First-click direction: text sorts A→Z, numbers/ETA sort most-useful first.
fn default_desc(col: DlSort) -> bool {
    !matches!(col, DlSort::Name | DlSort::State | DlSort::Eta)
}

/// Stable sort of the torrent list by one column.
pub(crate) fn sort_downloads(rows: &mut [crate::qbittorrent::QbtTorrent], col: DlSort, desc: bool) {
    rows.sort_by(|a, b| {
        let ord = match col {
            DlSort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            DlSort::Size => a.size.cmp(&b.size),
            DlSort::Progress => a
                .progress
                .partial_cmp(&b.progress)
                .unwrap_or(std::cmp::Ordering::Equal),
            DlSort::State => a.state.cmp(&b.state),
            DlSort::Dl => a.dlspeed.cmp(&b.dlspeed),
            DlSort::Up => a.upspeed.cmp(&b.upspeed),
            DlSort::Eta => a.eta.cmp(&b.eta),
        };
        if desc { ord.reverse() } else { ord }
    });
}

/// Filter torrents by a case-insensitive substring of name or state label.
pub(crate) fn filter_downloads(
    rows: &[crate::qbittorrent::QbtTorrent],
    query: &str,
) -> Vec<crate::qbittorrent::QbtTorrent> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return rows.to_vec();
    }
    rows.iter()
        .filter(|t| {
            t.name.to_lowercase().contains(&q) || state_label(&t.state).to_lowercase().contains(&q)
        })
        .cloned()
        .collect()
}

/// Downloads column widths for the current font size. Text/bar columns scale
/// with `font_size` from the 14 pt baseline; the Actions pill column does not
/// (its buttons use a fixed 12 pt label and 28 pt height).
#[allow(clippy::too_many_arguments)]
fn downloads_col_widths(
    phone: bool,
    compact: bool,
    fs: f32,
) -> (f32, f32, f32, f32, f32, f32, f32, f32) {
    let (size, prog, bar, state, dl, up, eta) = if phone {
        (0.0, 88.0, 44.0, 0.0, 0.0, 0.0, 0.0)
    } else if compact {
        (64.0, 96.0, 56.0, 96.0, 66.0, 0.0, 0.0)
    } else {
        (72.0, 112.0, 70.0, 96.0, 66.0, 68.0, 58.0)
    };
    let actions = if phone || compact { 160.0 } else { 168.0 };
    let scale = (fs / super::results::REF_FONT_SIZE).max(1.0);
    let s = |w: f32| (w * scale).round();
    (
        s(size),
        s(prog),
        s(bar),
        s(state),
        s(dl),
        s(up),
        s(eta),
        actions,
    )
}

/// Fitted Downloads-table width and the Name column floor. `exact_sum` covers
/// the fixed columns (including Actions), `gaps` the item spacing egui_extras
/// inserts between every column pair. Name absorbs the slack; only when the
/// fixed columns alone cannot fit does the table exceed the budget and scroll.
pub(crate) fn downloads_table_w(
    viewport_w: f32,
    scroll_bar_w: f32,
    gaps: f32,
    exact_sum: f32,
    name_min: f32,
) -> (f32, f32) {
    let budget = super::results::table_width_budget(viewport_w, scroll_bar_w);
    let stretch = (budget - gaps).max(1.0);
    let name_floor = name_min.min((stretch - exact_sum).max(48.0));
    (stretch.max(exact_sum + name_floor), name_floor)
}

impl App {
    fn poll_downloads(&mut self) {
        while let Ok(msg) = self.downloads.rx.try_recv() {
            match msg {
                DownloadMsg::List(res) => {
                    self.downloads.loading = false;
                    self.downloads.started = None;
                    match res {
                        Ok(rows) => {
                            self.downloads.rows = rows;
                            self.downloads.error = None;
                        }
                        Err(e) => self.downloads.error = Some(e),
                    }
                }
                DownloadMsg::Action { hash, act, res } => {
                    self.downloads.acting.remove(&hash);
                    match res {
                        Ok(()) => {
                            self.toast(
                                match act {
                                    DownloadAct::Pause => "Paused in qBittorrent",
                                    DownloadAct::Resume => "Resumed in qBittorrent",
                                    DownloadAct::Remove { delete_files } => {
                                        if delete_files {
                                            "Removed from qBittorrent (files deleted)"
                                        } else {
                                            "Removed from qBittorrent"
                                        }
                                    }
                                },
                                self.pal.green,
                            );
                        }
                        Err(e) => self.toast(&e, self.pal.red),
                    }
                    // Re-read immediately so the row flips to the new state.
                    self.downloads.last_fetch = None;
                }
            }
        }
        if self.downloads.loading && crate::fetch_expired(self.downloads.started) {
            self.downloads.loading = false;
            self.downloads.started = None;
            self.downloads.error = Some("qBittorrent did not answer in time".into());
        }
        let due = self
            .downloads
            .last_fetch
            .is_none_or(|t| t.elapsed() >= DOWNLOAD_REFRESH);
        if !self.downloads.loading && due {
            self.start_downloads_fetch();
        }
    }

    fn spawn_download_action(&mut self, hash: String, act: DownloadAct) {
        if !self.downloads.acting.insert(hash.clone()) {
            return;
        }
        let Some(q) = Qbt::from_cfg(&self.cfg) else {
            self.downloads.acting.remove(&hash);
            self.toast(&crate::qbittorrent::not_configured_hint(), self.pal.sub);
            return;
        };
        let tx = self.downloads.tx.clone();
        std::thread::spawn(move || {
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match act {
                DownloadAct::Pause => q.pause(&hash),
                DownloadAct::Resume => q.resume(&hash),
                DownloadAct::Remove { delete_files } => q.remove_torrent(&hash, delete_files),
            }))
            .unwrap_or_else(|_| Err("qBittorrent action failed unexpectedly".into()));
            let _ = tx.send(DownloadMsg::Action { hash, act, res });
            crate::wake_ui();
        });
    }

    fn start_downloads_fetch(&mut self) {
        if self.downloads.loading {
            return;
        }
        let Some(q) = Qbt::from_cfg(&self.cfg) else {
            self.downloads.error = Some(crate::qbittorrent::not_configured_hint());
            self.downloads.last_fetch = Some(Instant::now());
            return;
        };
        self.downloads.loading = true;
        self.downloads.started = Some(Instant::now());
        self.downloads.last_fetch = Some(Instant::now());
        self.downloads.error = None;
        let tx = self.downloads.tx.clone();
        std::thread::spawn(move || {
            // A panic is reported through the channel so `loading` cannot stick.
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| q.torrents()))
                .unwrap_or_else(|_| Err("qBittorrent torrent list failed unexpectedly".into()));
            let _ = tx.send(DownloadMsg::List(res));
            crate::wake_ui();
        });
    }

    pub(crate) fn draw_downloads(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let fs = self.cfg.font_size;
        self.poll_downloads();
        if self.downloads.loading {
            ctx.request_repaint_after(Duration::from_millis(120));
        } else {
            ctx.request_repaint_after(DOWNLOAD_REFRESH);
        }

        let n = self.downloads.rows.len();
        let rows_filtered = filter_downloads(&self.downloads.rows, &self.cfg.downloads_filter);
        let shown = rows_filtered.len();
        ui.add_space(SP4);
        ui.horizontal(|ui| {
            ui.add_space(SP5);
            let title = if n == 0 {
                "Downloads".to_string()
            } else if shown == n {
                format!("Downloads  ({n})")
            } else {
                format!("Downloads  ({shown} of {n})")
            };
            ui.label(
                RichText::new(title)
                    .font(FontId::proportional(18.0))
                    .color(self.pal.text)
                    .strong(),
            );
            if self.downloads.loading {
                ui.add_space(SP3);
                lbl(ui, "Refreshing…", self.pal.dim, fs - 2.0);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(SP5);
                if icon_text_btn(
                    ui,
                    SvgIcon::Refresh,
                    "Refresh",
                    self.pal.sub,
                    !self.downloads.loading,
                ) {
                    self.downloads.last_fetch = None;
                    self.start_downloads_fetch();
                }
            });
        });

        if n > 0 {
            ui.add_space(SP3);
            ui.horizontal(|ui| {
                ui.add_space(SP5);
                lbl(ui, "Filter:", self.pal.dim, fs);
                ui.add_space(SP2);
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.cfg.downloads_filter)
                        .desired_width(220.0)
                        .hint_text("filter torrents…")
                        .font(FontId::proportional(fs)),
                );
                // Same 400 ms debounce as the results filters; blur flushes now.
                if resp.changed() {
                    self.ui.filter_change_at = Some(Instant::now());
                }
                if resp.lost_focus() && self.ui.filter_change_at.take().is_some() {
                    let _ = save_cfg(&self.cfg);
                }
                if !self.cfg.downloads_filter.is_empty()
                    && ui
                        .add(
                            egui::Button::new(svg_image(SvgIcon::Close, ICON_SM, self.pal.sub))
                                .with_class(button_theme::GHOST),
                        )
                        .clicked()
                {
                    self.cfg.downloads_filter.clear();
                    self.ui.filter_change_at = Some(Instant::now());
                }
                if self.cfg.downloads_sort_col.is_some() {
                    ui.add_space(SP2);
                    if icon_text_btn(ui, SvgIcon::Close, "Reset sort", self.pal.sub, true) {
                        self.cfg.downloads_sort_col = None;
                        let _ = save_cfg(&self.cfg);
                    }
                }
            });
        }

        if let Some(err) = &self.downloads.error {
            ui.add_space(SP3);
            ui.horizontal(|ui| {
                ui.add_space(SP5);
                lbl(ui, err, self.pal.red, fs - 1.5);
            });
            if self.downloads.rows.is_empty() {
                ui.add_space(SP2);
                ui.horizontal(|ui| {
                    ui.add_space(SP5);
                    lbl(
                        ui,
                        &crate::qbittorrent::not_configured_hint(),
                        self.pal.dim,
                        fs - 1.5,
                    );
                });
            }
        }

        if n == 0 {
            ui.add_space(SP7 * 2.0);
            ui.vertical_centered(|ui| {
                ui.add(svg_image(SvgIcon::Download, 42.0, self.pal.accent));
                ui.add_space(SP4);
                let (title, hint) = if self.downloads.loading {
                    (
                        "Loading torrents…",
                        "Reading the list from qBittorrent".to_string(),
                    )
                } else if self.downloads.error.is_some() {
                    (
                        "qBittorrent list unavailable",
                        "Check Settings → Connections or start qBittorrent".to_string(),
                    )
                } else {
                    (
                        "No torrents in qBittorrent",
                        "Send a magnet from Search to start a download".to_string(),
                    )
                };
                lbl(ui, title, self.pal.sub, 18.0);
                ui.add_space(SP3);
                lbl(ui, &hint, self.pal.dim, fs);
            });
            return;
        }
        if shown == 0 {
            ui.add_space(SP7 * 2.0);
            ui.vertical_centered(|ui| {
                lbl(
                    ui,
                    &format!("No torrents match \"{}\"", self.cfg.downloads_filter.trim()),
                    self.pal.sub,
                    16.0,
                );
            });
            return;
        }

        ui.add_space(SP3);
        let pal = self.pal.clone();
        let mut rows = rows_filtered;
        if let Some(col) = self.cfg.downloads_sort_col {
            sort_downloads(&mut rows, col, self.cfg.downloads_sort_desc);
        }
        let (s_col, s_dir) = (self.cfg.downloads_sort_col, self.cfg.downloads_sort_desc);
        let mut new_sort: Option<DlSort> = None;
        let acting = self.downloads.acting.clone();
        let mut act: Option<(String, DownloadAct)> = None;
        let mut want_remove: Option<(String, String, bool)> = None;
        // <900 px drops upload/ETA; <700 px drops Size/State/speed too, so
        // Name + Progress + Pause/Remove still fit on a phone-width window
        // instead of hiding the actions past a horizontal scroll.
        let phone = ui.available_width() < 700.0;
        let compact = !phone && ui.available_width() < 900.0;
        let name_min = if phone {
            84.0
        } else if compact {
            136.0
        } else {
            220.0
        };
        let (size_w, prog_w, prog_bar_w, state_w, dl_w, up_w, eta_w, actions_w) =
            downloads_col_widths(phone, compact, fs);
        // Fixed (non-Name) column widths in display order.
        let mut fixed: Vec<f32> = Vec::new();
        let mut heads: Vec<(Option<DlSort>, &str)> = vec![(Some(DlSort::Name), "Name")];
        if !phone {
            fixed.push(size_w);
            heads.push((Some(DlSort::Size), "Size"));
        }
        fixed.push(prog_w);
        heads.push((Some(DlSort::Progress), "Progress"));
        if !phone {
            fixed.push(state_w);
            heads.push((Some(DlSort::State), "State"));
            fixed.push(dl_w);
            heads.push((Some(DlSort::Dl), "↓"));
        }
        if !phone && !compact {
            fixed.extend([up_w, eta_w]);
            heads.extend([(Some(DlSort::Up), "↑"), (Some(DlSort::Eta), "ETA")]);
        }
        fixed.push(actions_w);
        heads.push((None, "Actions"));
        let fixed_sum: f32 = fixed.iter().sum();
        glass_card_frame(&pal).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let viewport_w = ui.available_width();
            let scroll_bar_w = ui.spacing().scroll.bar_inner_margin
                + ui.spacing().scroll.bar_outer_margin
                + ui.spacing().scroll.bar_width;
            let gaps = super::results::table_gaps(ui, heads.len());
            let (table_w, name_floor) =
                downloads_table_w(viewport_w, scroll_bar_w, gaps, fixed_sum, name_min);
            egui::ScrollArea::both()
                .id_salt("downloads_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_width(table_w);
                    ui.set_max_width(table_w);
                    let mut tb = TableBuilder::new(ui)
                        .striped(false)
                        .resizable(false)
                        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                        .column(Column::remainder().at_least(name_floor).clip(true));
                    for w in &fixed {
                        tb = tb.column(Column::exact(*w));
                    }
                    tb.header(30.0, |mut header| {
                        for (col, h) in heads {
                            header.col(|ui| {
                                let Some(col) = col else {
                                    lbl(ui, h, pal.sub, fs - 2.0);
                                    return;
                                };
                                let on = s_col == Some(col);
                                let resp = ui.interact(
                                    ui.max_rect(),
                                    egui::Id::unique(("dl_sort_hdr", h)),
                                    egui::Sense::click(),
                                );
                                if resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = SP1;
                                    lbl(ui, h, if on { pal.accent } else { pal.sub }, fs - 2.0);
                                    if on {
                                        let icon = if s_dir {
                                            SvgIcon::SortDesc
                                        } else {
                                            SvgIcon::SortAsc
                                        };
                                        svg_icon(ui, icon, ICON_XS, pal.accent);
                                    }
                                });
                                if resp.clicked() {
                                    new_sort = Some(col);
                                }
                            });
                        }
                    })
                    .body(|mut body| {
                        for t in &rows {
                            body.row(ROW_HEIGHT_NORMAL, |mut row| {
                                row.col(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&t.name)
                                                .font(FontId::proportional(fs - 1.0))
                                                .color(pal.text),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&t.name);
                                });
                                if !phone {
                                    row.col(|ui| {
                                        lbl(ui, &fmt_size(t.size), pal.sub, fs - 1.5);
                                    });
                                }
                                row.col(|ui| {
                                    progress_cell(
                                        ui,
                                        t.progress.clamp(0.0, 1.0) as f32,
                                        &pal,
                                        fs,
                                        prog_bar_w,
                                    );
                                });
                                if !phone {
                                    row.col(|ui| {
                                        lbl(
                                            ui,
                                            state_label(&t.state),
                                            state_color(&t.state, &pal),
                                            fs - 1.5,
                                        );
                                    });
                                    row.col(|ui| {
                                        let s = if t.dlspeed > 0 {
                                            format!("{}/s", fmt_size(t.dlspeed))
                                        } else {
                                            "—".into()
                                        };
                                        lbl(ui, &s, pal.sub, fs - 1.5);
                                    });
                                }
                                if !phone && !compact {
                                    row.col(|ui| {
                                        let s = if t.upspeed > 0 {
                                            format!("{}/s", fmt_size(t.upspeed))
                                        } else {
                                            "—".into()
                                        };
                                        lbl(ui, &s, pal.sub, fs - 1.5);
                                    });
                                    row.col(|ui| {
                                        lbl(ui, &eta_label(t.eta), pal.sub, fs - 1.5);
                                    });
                                }
                                row.col(|ui| {
                                    let paused = is_paused(&t.state);
                                    let busy = acting.contains(&t.hash);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = SP1;
                                        let (label, icon, color, act_on_click, tip) = if paused {
                                            (
                                                "Resume",
                                                SvgIcon::Play,
                                                pal.green,
                                                DownloadAct::Resume,
                                                "Resume torrent in qBittorrent",
                                            )
                                        } else {
                                            (
                                                "Pause",
                                                SvgIcon::Pause,
                                                pal.sub,
                                                DownloadAct::Pause,
                                                "Pause torrent in qBittorrent",
                                            )
                                        };
                                        if action_icon_btn(ui, icon, label, color, !busy, tip) {
                                            act = Some((t.hash.clone(), act_on_click));
                                        }
                                        if action_icon_btn(
                                            ui,
                                            SvgIcon::Trash,
                                            "Remove",
                                            pal.red,
                                            !busy,
                                            "Remove torrent from qBittorrent…",
                                        ) {
                                            want_remove = Some((
                                                t.hash.clone(),
                                                t.name.clone(),
                                                t.progress > 0.0,
                                            ));
                                        }
                                    });
                                });
                            });
                        }
                    });
                });
        });
        if let Some(col) = new_sort {
            if self.cfg.downloads_sort_col == Some(col) {
                self.cfg.downloads_sort_desc = !self.cfg.downloads_sort_desc;
            } else {
                self.cfg.downloads_sort_col = Some(col);
                self.cfg.downloads_sort_desc = default_desc(col);
            }
            let _ = save_cfg(&self.cfg);
        }
        if let Some((hash, act)) = act {
            self.spawn_download_action(hash, act);
        }
        if let Some((hash, name, has_files)) = want_remove {
            self.downloads.pending_remove = Some(PendingRemove {
                hash,
                name,
                has_files,
                delete_files: false,
            });
        }
        self.draw_remove_confirm(ctx);
    }

    /// Yes/no confirmation before removing a torrent, with an opt-in
    /// "delete downloaded files" checkbox.
    fn draw_remove_confirm(&mut self, ctx: &egui::Context) {
        let Some(p) = self.downloads.pending_remove.as_ref() else {
            return;
        };
        let hash = p.hash.clone();
        let name = p.name.clone();
        let has_files = p.has_files;
        let mut delete_files = has_files && p.delete_files;
        let pal = self.pal.clone();
        let fs = self.cfg.font_size;
        let mut cancel = false;
        let mut confirm = false;
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("remove_scrim"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let resp = ui.allocate_rect(screen, egui::Sense::click());
                ui.painter()
                    .rect_filled(screen, 0.0, Color32::from_black_alpha(110));
                if resp.clicked() {
                    cancel = true;
                }
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        egui::Window::new("Remove torrent?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .frame(glass_window_frame(&pal))
            .show(ctx, |ui| {
                ui.set_max_width(460.0);
                lbl(
                    ui,
                    &format!("Remove \"{name}\" from qBittorrent?"),
                    pal.text,
                    fs,
                );
                ui.add_space(SP3);
                if has_files
                    && v_checkbox(
                        ui,
                        delete_files,
                        "Also delete the downloaded files from disk",
                        pal.red,
                    )
                    .clicked()
                {
                    delete_files = !delete_files;
                }
                ui.add_space(if has_files { SP4 } else { SP2 });
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), 30.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        let col = if delete_files { pal.red } else { pal.accent };
                        let label = if delete_files {
                            "Remove + delete files"
                        } else {
                            "Remove torrent"
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(label)
                                        .font(FontId::proportional(fs))
                                        .color(col),
                                )
                                .fill(tint(col, 30))
                                .stroke(Stroke::new(1.0, tint(col, 160)))
                                .corner_radius(R_LG)
                                .min_size(Vec2::new(140.0, 30.0)),
                            )
                            .clicked()
                        {
                            confirm = true;
                        }
                        ui.add_space(SP3);
                        if outline_btn(ui, "Cancel", pal.sub) {
                            cancel = true;
                        }
                    },
                );
            });
        if let Some(p) = self.downloads.pending_remove.as_mut() {
            p.delete_files = delete_files;
        }
        if cancel {
            self.downloads.pending_remove = None;
        } else if confirm {
            self.downloads.pending_remove = None;
            self.spawn_download_action(hash, DownloadAct::Remove { delete_files });
        }
    }
}

/// Rounded glass progress bar with a soft sheen and a tabular percentage.
fn progress_cell(ui: &mut egui::Ui, p: f32, pal: &Pal, fs: f32, bar_w: f32) {
    let p = p.clamp(0.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(bar_w, 8.0), egui::Sense::hover());
    let r = egui::CornerRadius::same(R_SM as u8);
    let painter = ui.painter();
    painter.rect_filled(rect, r, tint(pal.surface2, 230));
    if p > 0.0 {
        let w = (rect.width() * p).max(8.0);
        let fill = egui::Rect::from_min_size(rect.min, Vec2::new(w, rect.height()));
        let col = if p >= 0.999 { pal.green } else { pal.accent };
        painter.rect_filled(fill, r, col);
        if w > 10.0 {
            let sheen =
                egui::Rect::from_min_size(fill.min + Vec2::new(3.0, 1.0), Vec2::new(w - 6.0, 2.0));
            painter.rect_filled(sheen, r, tint(Color32::WHITE, 42));
        }
    }
    ui.add_space(SP1);
    let col = if p >= 0.999 { pal.green } else { pal.sub };
    lbl(ui, &format!("{:.0}%", p * 100.0), col, fs - 2.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qbittorrent::QbtTorrent;

    #[test]
    fn eta_labels_cover_infinity_never_and_hms() {
        assert_eq!(eta_label(8640000), "∞");
        assert_eq!(eta_label(0), "—");
        assert_eq!(eta_label(-1), "—");
        assert_eq!(eta_label(45), "45s");
        assert_eq!(eta_label(90), "1m 30s");
        assert_eq!(eta_label(3661), "1h 01m");
    }

    #[test]
    fn paused_states_are_recognised() {
        for s in ["pausedDL", "pausedUP", "stoppedDL", "stoppedUP"] {
            assert!(is_paused(s), "{s}");
        }
        for s in ["downloading", "stalledDL", "uploading", "queuedDL", ""] {
            assert!(!is_paused(s), "{s}");
        }
    }

    #[test]
    fn state_labels_cover_qbt_states() {
        assert_eq!(state_label("downloading"), "Downloading");
        assert_eq!(state_label("stalledDL"), "Stalled");
        assert_eq!(state_label("uploading"), "Seeding");
        assert_eq!(state_label("pausedUP"), "Paused");
        assert_eq!(state_label("error"), "Error");
        assert_eq!(state_label("customState"), "customState");
    }

    #[test]
    fn torrent_defaults_accept_missing_fields() {
        let t: QbtTorrent = serde_json::from_str(r#"{"name":"x","progress":0.25}"#).expect("json");
        assert_eq!(t.name, "x");
        assert_eq!(t.state, "");
        assert_eq!(t.size, 0);
        assert!((t.progress - 0.25).abs() < 1e-9);
    }

    #[test]
    fn sort_downloads_orders_each_column_both_ways() {
        let mk = |name: &str, size: u64, progress: f64, eta: i64| QbtTorrent {
            hash: name.to_string(),
            name: name.to_string(),
            size,
            progress,
            state: "downloading".to_string(),
            dlspeed: size / 10,
            upspeed: size / 100,
            eta,
        };
        let base = vec![
            mk("bravo.mkv", 300, 0.5, 120),
            mk("Alpha.mkv", 100, 0.9, 10),
            mk("charlie.mkv", 200, 0.1, 8640000),
        ];
        let mut v = base.clone();
        sort_downloads(&mut v, DlSort::Name, false);
        assert_eq!(v[0].name, "Alpha.mkv");
        assert_eq!(v[2].name, "charlie.mkv");
        let mut v = base.clone();
        sort_downloads(&mut v, DlSort::Progress, true);
        assert!((v[0].progress - 0.9).abs() < 1e-9);
        assert!((v[2].progress - 0.1).abs() < 1e-9);
        let mut v = base.clone();
        sort_downloads(&mut v, DlSort::Eta, false);
        assert_eq!(v[0].eta, 10);
        assert_eq!(v[2].eta, 8640000);
        let mut v = base.clone();
        sort_downloads(&mut v, DlSort::Size, true);
        assert_eq!(v[0].size, 300);
        // First click: text A→Z, numbers/ETA most-useful-first.
        assert!(!default_desc(DlSort::Name));
        assert!(!default_desc(DlSort::Eta));
        assert!(default_desc(DlSort::Progress));
        assert!(default_desc(DlSort::Dl));
    }

    #[test]
    fn downloads_table_fits_the_window_without_a_horizontal_bar() {
        let (bar, gaps) = (14.0, super::results::table_gaps_for(8.0, 0.0, 8));
        let (size_w, prog_w, _, state_w, dl_w, up_w, eta_w, actions_w) =
            downloads_col_widths(false, false, 14.0);
        let fixed = size_w + prog_w + state_w + dl_w + up_w + eta_w + actions_w;
        assert_eq!(fixed, 640.0);
        // 1084 px window (959 pt inside the card, ppp 1.1), 8 columns.
        let (table_w, name_floor) = downloads_table_w(959.0, bar, gaps, fixed, 220.0);
        assert!(
            table_w + gaps <= 959.0 - bar - 20.0 + 0.01,
            "{table_w} + {gaps} overflows"
        );
        // Name keeps its readable width; nothing has to truncate to fit.
        assert_eq!(name_floor, 220.0);
        // A smaller window makes Name yield before the table scrolls.
        let (_, small_floor) = downloads_table_w(880.0, bar, gaps, fixed, 220.0);
        assert!((48.0..220.0).contains(&small_floor), "{small_floor}");
        // A tiny window cannot fit the fixed columns: scroll, keep Name's floor.
        let (tiny_w, tiny_floor) = downloads_table_w(400.0, bar, gaps, fixed, 220.0);
        assert_eq!(tiny_floor, 48.0);
        assert_eq!(tiny_w, fixed + 48.0);
    }

    #[test]
    fn filter_downloads_matches_name_and_state_case_insensitively() {
        let mk = |name: &str, state: &str| QbtTorrent {
            hash: name.to_string(),
            name: name.to_string(),
            size: 0,
            progress: 0.0,
            state: state.to_string(),
            dlspeed: 0,
            upspeed: 0,
            eta: 0,
        };
        let rows = vec![
            mk("Ubuntu.iso", "downloading"),
            mk("Arch.iso", "pausedDL"),
            mk("Fedora.iso", "uploading"),
        ];
        assert_eq!(filter_downloads(&rows, "").len(), 3);
        assert_eq!(filter_downloads(&rows, "  ").len(), 3);
        assert_eq!(filter_downloads(&rows, "UBUNTU")[0].name, "Ubuntu.iso");
        assert_eq!(filter_downloads(&rows, "seeding")[0].name, "Fedora.iso");
        assert_eq!(filter_downloads(&rows, "paused")[0].name, "Arch.iso");
        assert!(filter_downloads(&rows, "nope").is_empty());
    }

    #[test]
    fn downloads_columns_scale_with_font_size() {
        let base = downloads_col_widths(false, false, 14.0);
        let big = downloads_col_widths(false, false, 16.0);
        // 16 pt: Size 72 -> 82, Progress 112 -> 128, State 96 -> 110, bar 70 -> 80.
        assert_eq!(base.0, 72.0);
        assert_eq!((big.0, big.1, big.2, big.3), (82.0, 128.0, 80.0, 110.0));
        // Actions pill column keeps its fixed width (12 pt pill labels).
        assert_eq!(big.7, base.7);
        // Smaller fonts never shrink below the baseline.
        assert_eq!(downloads_col_widths(false, false, 12.0), base);
        // Still fits a 1084 px window at 16 pt (Name yields to its floor, no scroll).
        let (bar, gaps) = (14.0, super::results::table_gaps_for(8.0, 0.0, 8));
        let fixed16 = big.0 + big.1 + big.3 + big.4 + big.5 + big.6 + big.7;
        let (table_w, name_floor) = downloads_table_w(959.0, bar, gaps, fixed16, 220.0);
        assert!(table_w + gaps <= 959.0 - bar - 20.0 + 0.01);
        assert!(name_floor >= 48.0);
    }
}
