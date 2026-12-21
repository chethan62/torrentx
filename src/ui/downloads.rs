//! Downloads tab: the live qBittorrent torrent list.

use super::*;

use crate::app::{App, DownloadMsg};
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
                DownloadMsg::Action { hash, pause, res } => {
                    self.downloads.acting.remove(&hash);
                    match res {
                        Ok(()) => {
                            let msg = if pause {
                                "Paused in qBittorrent"
                            } else {
                                "Resumed in qBittorrent"
                            };
                            self.toast(msg, self.pal.green);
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

    fn spawn_download_action(&mut self, hash: String, pause: bool) {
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
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if pause {
                    q.pause(&hash)
                } else {
                    q.resume(&hash)
                }
            }))
            .unwrap_or_else(|_| Err("qBittorrent action failed unexpectedly".into()));
            let _ = tx.send(DownloadMsg::Action { hash, pause, res });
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
        ui.add_space(SP4);
        ui.horizontal(|ui| {
            ui.add_space(SP5);
            let title = if n > 0 {
                format!("Downloads  ({n})")
            } else {
                "Downloads".to_string()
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

        ui.add_space(SP3);
        let pal = self.pal.clone();
        let rows = self.downloads.rows.clone();
        let acting = self.downloads.acting.clone();
        let mut act: Option<(String, bool)> = None;
        egui::ScrollArea::both()
            .id_salt("downloads_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                TableBuilder::new(ui)
                    .striped(false)
                    .resizable(false)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::remainder().at_least(220.0).clip(true))
                    .column(Column::exact(90.0))
                    .column(Column::exact(140.0))
                    .column(Column::exact(110.0))
                    .column(Column::exact(90.0))
                    .column(Column::exact(90.0))
                    .column(Column::exact(80.0))
                    .column(Column::exact(86.0))
                    .header(30.0, |mut header| {
                        for h in [
                            "Name", "Size", "Progress", "State", "↓", "↑", "ETA", "Actions",
                        ] {
                            header.col(|ui| {
                                lbl(ui, h, pal.sub, fs - 2.0);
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
                                row.col(|ui| {
                                    lbl(ui, &fmt_size(t.size), pal.sub, fs - 1.5);
                                });
                                row.col(|ui| {
                                    ui.add(
                                        egui::ProgressBar::new(t.progress.clamp(0.0, 1.0) as f32)
                                            .show_percentage()
                                            .desired_width(124.0),
                                    );
                                });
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
                                row.col(|ui| {
                                    let paused = is_paused(&t.state);
                                    let busy = acting.contains(&t.hash);
                                    let label = if paused { "Resume" } else { "Pause" };
                                    let color = if paused { pal.green } else { pal.sub };
                                    if ui
                                        .add_enabled(
                                            !busy,
                                            egui::Button::new(
                                                RichText::new(label)
                                                    .font(FontId::proportional(fs - 2.0))
                                                    .color(color),
                                            )
                                            .with_class(button_theme::OUTLINE)
                                            .min_size(egui::vec2(64.0, 24.0)),
                                        )
                                        .on_hover_text(if paused {
                                            "Resume torrent in qBittorrent"
                                        } else {
                                            "Pause torrent in qBittorrent"
                                        })
                                        .clicked()
                                    {
                                        act = Some((t.hash.clone(), !paused));
                                    }
                                });
                            });
                        }
                    });
            });
        if let Some((hash, pause)) = act {
            self.spawn_download_action(hash, pause);
        }
    }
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
}
