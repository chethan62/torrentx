//! header drawing methods.

use super::*;

use crate::app::App;
use crate::conncheck::Service;
use crate::lock_or_recover;

impl App {
    pub(crate) fn draw_header(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("hdr")
            .default_size(52.0)
            .frame(glass_panel_frame(&self.pal))
            .show(ui, |ui| {
                // The wrapped logo row and the right-to-left control block
                // cannot share one line once the window is phone-width: the
                // right-hand layout was left ~0 px and the tab labels clipped
                // to "arch". Below NARROW_W they get a row each.
                // Below ~980 px the single-row header (logo + six tabs + theme
                // picker + Settings + status dot) clips RSS/About under the
                // right-hand controls; use the three-row narrow header instead.
                if narrow(ui.available_width()) || ui.available_width() < 980.0 {
                    self.header_narrow(ui);
                } else {
                    self.header_wide(ui);
                }
            });
    }

    /// Wide: logo, tabs and the right-hand controls share one row.
    fn header_wide(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(MARGIN_DEFAULT + 2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                self.header_logo(ui);
                ui.add_space(SP5);
                ui.separator();
                ui.add_space(SP3);
                self.header_tabs(ui);
            });
            self.header_right(ui);
        });
    }

    /// Narrow: three rows — logo with the status dot, then the two controls,
    /// then the tabs. One row for all of it needs ~385 px (measured: the theme
    /// picker clamps at 110 and the wordmark + version pill take the rest), so
    /// at 360 the closing "X" was painted under the combo box.
    fn header_narrow(&mut self, ui: &mut egui::Ui) {
        ui.add_space(SP1);
        ui.horizontal(|ui| {
            self.header_logo(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(SP4);
                self.header_dot(ui);
            });
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(SP4);
            self.header_theme(ui);
            ui.add_space(SP4);
            self.header_settings(ui);
        });
        // Tighter pill padding: at the wide spacing the fourth tab (About)
        // wrapped onto a line of its own, costing 30 px of the header.
        ui.scope(|ui| {
            ui.spacing_mut().button_padding = Vec2::new(SP2, SP1);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(SP2);
                self.header_tabs(ui);
            });
        });
        ui.add_space(SP1);
    }

    /// Wordmark + version pill.
    fn header_logo(&mut self, ui: &mut egui::Ui) {
        // Logo
        ui.label(
            RichText::new("Torrent")
                .font(FontId::monospace(16.0))
                .strong()
                .color(self.pal.text),
        );
        ui.label(
            RichText::new("X")
                .font(FontId::monospace(16.0))
                .strong()
                .color(self.pal.accent),
        );
        egui::Frame::NONE
            .fill(tint(self.pal.accent, 28))
            .corner_radius(R_LG)
            .inner_margin(margin(SP2, SP1))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(env!("CARGO_PKG_VERSION"))
                        .size(11.0)
                        .color(self.pal.accent),
                );
            });
    }

    /// The four tabs, shared by both header shapes.
    fn header_tabs(&mut self, ui: &mut egui::Ui) {
        // Tabs (SVG icon + label)
        for (icon, label, tip, tab) in [
            (SvgIcon::Search, "Search", "Search torrents", Tab::Search),
            (SvgIcon::Star, "Favorites", "Saved torrents", Tab::Favorites),
            (
                SvgIcon::Download,
                "Downloads",
                "qBittorrent torrent list",
                Tab::Downloads,
            ),
            (SvgIcon::Rss, "RSS", "RSS feed reader", Tab::Rss),
            (SvgIcon::Bell, "Watches", "Saved searches", Tab::Watches),
            (SvgIcon::Info, "About", "About TorrentX", Tab::About),
        ] {
            let active = self.ui.tab == tab;
            // Favorites carries a count because it is a saved set you act on.
            // Search used to repeat its result count here too — that number is
            // already in the summary row and the status line, so it was noise.
            let unseen: usize = self.watch.last_new.iter().sum();
            let badge = if tab == Tab::Favorites && !self.cfg.favorites.is_empty() {
                format!(" {}", self.cfg.favorites.len())
            } else if tab == Tab::Downloads && !self.downloads.rows.is_empty() {
                format!(" {}", self.downloads.rows.len())
            } else if tab == Tab::Watches && unseen > 0 {
                format!(" {unseen}")
            } else {
                String::new()
            };
            let col = if active {
                self.pal.accent
            } else {
                self.pal.sub
            };
            // One widget for icon + label: clicking the
            // symbol switches tabs too, not just the text.
            let clicked = icon_text_tab(
                ui,
                icon,
                &format!("{label}{badge}"),
                col,
                active,
                self.pal.accent,
            )
            .on_hover_text(tip)
            .clicked();
            if clicked && self.ui.tab != tab {
                if tab != Tab::Favorites {
                    self.ui.fav_search.clear();
                }
                self.set_tab(tab);
                self.close_detail();
                // Clear cross-tab hover/selection state so a
                // stale row highlight never bleeds into the
                // newly shown tab's table.
                self.ui.hovered = None;
                self.rss.rss_detail = None;
            }
            ui.add_space(SP1);
        }
    }

    /// Theme picker, Settings and the Jackett status dot, right-aligned.
    fn header_right(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(SP4);
            self.header_dot(ui);
            self.header_settings(ui);
            ui.add_space(SP4);
            self.header_theme(ui);
            ui.add_space(SP4);
        });
    }

    /// Jackett connection status dot.
    fn header_dot(&mut self, ui: &mut egui::Ui) {
        if let Some(ok) = self.net.jackett_ok {
            let server = if self.cfg.prowlarr_active() {
                "Prowlarr"
            } else {
                "Jackett"
            };
            let (col, tip) = if ok {
                (self.pal.green, format!("{server} connected"))
            } else {
                (
                    self.pal.red,
                    format!("{server} unreachable — check Settings"),
                )
            };
            ui.add(svg_image(SvgIcon::Circle, ICON_SM, col))
                .on_hover_text(tip);
        } else {
            ui.add(svg_image(SvgIcon::CircleDot, ICON_SM, self.pal.dim))
                .on_hover_text(if self.cfg.prowlarr_active() {
                    "Checking Prowlarr…"
                } else {
                    "Checking Jackett…"
                });
        }
        ui.add_space(SP3);
    }

    /// The Settings pill: the gear is inside the button, so the pill frames
    /// icon and label together instead of floating beside a text-only button.
    fn header_settings(&mut self, ui: &mut egui::Ui) {
        let sa = self.ui.show_settings;
        let set_col = if sa { self.pal.accent } else { self.pal.sub };
        if icon_text_tab(
            ui,
            SvgIcon::Settings,
            "Settings",
            set_col,
            sa,
            self.pal.accent,
        )
        .clicked()
        {
            self.set_settings_open(!self.ui.show_settings);
        }
        ui.add_space(SP4);
    }

    /// Theme picker. The width adapts to the space left in its row, so the
    /// control never pushes past the window edge at narrow widths.
    fn header_theme(&mut self, ui: &mut egui::Ui) {
        let ac = self.cfg.theme.accent_color();
        let theme_w = ui.available_width().clamp(110.0, 155.0);
        egui::ComboBox::from_id_salt("theme_cb")
            .selected_text(
                RichText::new(self.cfg.theme.name())
                    .font(FontId::proportional(13.0))
                    .color(ac),
            )
            .width(theme_w)
            .show_ui(ui, |ui| {
                ui.label(RichText::new("─ Dark ─").size(11.0).color(self.pal.dim));
                for t in Theme::all().iter().filter(|t| !t.is_light()) {
                    let col = t.accent_color();
                    let on = &self.cfg.theme == t;
                    if ui
                        .add(egui::Button::selectable(
                            on,
                            RichText::new(format!("  {}", t.name()))
                                .font(FontId::proportional(13.0))
                                .color(col),
                        ))
                        .clicked()
                    {
                        self.set_theme(t.clone());
                    }
                }
                ui.add_space(SP1);
                ui.label(RichText::new("─ Light ─").size(11.0).color(self.pal.dim));
                for t in Theme::all().iter().filter(|t| t.is_light()) {
                    let col = t.accent_color();
                    let on = &self.cfg.theme == t;
                    if ui
                        .add(egui::Button::selectable(
                            on,
                            RichText::new(format!("  {}", t.name()))
                                .font(FontId::proportional(13.0))
                                .color(col),
                        ))
                        .clicked()
                    {
                        self.set_theme(t.clone());
                    }
                }
            });
    }
}

// ─── Settings panel ────────────────────────────────────────────────────────

impl App {
    pub(crate) fn draw_settings_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (label, page, tip) in [
                (
                    "Connections",
                    crate::app::SettingsPage::Connections,
                    "Servers, API keys and player",
                ),
                (
                    "Display",
                    crate::app::SettingsPage::Display,
                    "Density, scale, theme options and behaviour toggles",
                ),
                (
                    "Columns",
                    crate::app::SettingsPage::Columns,
                    "Visible result columns and their order",
                ),
                (
                    "Cardigann",
                    crate::app::SettingsPage::Cardigann,
                    "Per-definition Cardigann settings and extra links",
                ),
            ] {
                let on = self.ui.settings_page == page;
                let mut b = egui::Button::new(
                    RichText::new(label)
                        .font(FontId::proportional(12.5))
                        .color(if on { self.pal.bg } else { self.pal.sub }),
                )
                .with_class(button_theme::CHIP);
                if on {
                    b = b.with_class(egui::Button::CLASS_SELECTED);
                }
                if ui.add(b).on_hover_text(tip).clicked() {
                    self.ui.settings_page = page;
                }
                ui.add_space(SP1);
            }
            // On a narrow window (phone) the hint would be laid over the chips by
            // the wrapped layout and steal their clicks, so only draw it when
            // there is room left on the row.
            if ui.ctx().content_rect().width() > 900.0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    lbl(
                        ui,
                        "Servers, display, columns & Cardigann",
                        self.pal.sub,
                        11.5,
                    );
                });
            }
        });
        ui.add_space(SP4);
        match self.ui.settings_page {
            crate::app::SettingsPage::Connections => {
                glass_card_frame(&self.pal).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.settings_connection(ui);
                });
            }
            crate::app::SettingsPage::Display => {
                glass_card_frame(&self.pal).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.settings_display(ui);
                });
                ui.add_space(SP4);
                glass_card_frame(&self.pal).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    lbl(ui, "BEHAVIOUR", self.pal.sub, 12.0);
                    ui.add_space(SP2);
                    self.settings_toggles(ui);
                });
            }
            crate::app::SettingsPage::Columns => {
                glass_card_frame(&self.pal).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.settings_columns(ui);
                });
            }
            crate::app::SettingsPage::Cardigann => {
                glass_card_frame(&self.pal).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.settings_cardigann(ui);
                });
            }
        }
    }

    /// Settings → Cardigann: per-definition `settings:` overrides and extra
    /// base links, saved in the same config as everything else on Save. The
    /// catalogue is loaded lazily from the engine's `cardigann_definitions`
    /// ABI call so the window stays cheap to open.
    fn settings_cardigann(&mut self, ui: &mut egui::Ui) {
        lbl(ui, "CARDIGANN DEFINITIONS", self.pal.sub, 12.0);
        ui.add_space(SP2);
        lbl(
            ui,
            "Each definition's settings: fields, saved as overrides (config.json cardigann_config). Empty keeps the definition default; Reset removes the override. Extra links are tried before the definition's own links.",
            self.pal.sub,
            11.5,
        );
        ui.add_space(SP2);
        if self.ui.cardigann_defs.is_none() {
            self.ui.cardigann_defs = Some(crate::cardigann::definitions());
        }
        if let Some(Err(e)) = self.ui.cardigann_defs.as_ref() {
            lbl(
                ui,
                &format!("Could not load definitions: {e}"),
                self.pal.red,
                12.0,
            );
            return;
        }
        let mut filter = self.ui.cardigann_filter.clone();
        ui.horizontal_wrapped(|ui| {
            lbl(ui, "Find", self.pal.sub, 12.0);
            ui.add(
                egui::TextEdit::singleline(&mut filter)
                    .desired_width(240.0)
                    .hint_text("id or name"),
            );
        });
        if filter != self.ui.cardigann_filter {
            self.ui.cardigann_filter = filter;
        }
        let f = self.ui.cardigann_filter.to_lowercase();
        let matches: Vec<(String, String)> = match self.ui.cardigann_defs.as_ref() {
            Some(Ok(defs)) => defs
                .iter()
                .filter(|d| {
                    f.is_empty()
                        || d.id.to_lowercase().contains(&f)
                        || d.name.to_lowercase().contains(&f)
                })
                .take(200)
                .map(|d| (d.id.clone(), d.name.clone()))
                .collect(),
            _ => Vec::new(),
        };
        let sel = self.ui.cardigann_sel.clone();
        let mut new_sel: Option<String> = None;
        egui::ScrollArea::vertical()
            .id_salt("cg_defs")
            .max_height(150.0)
            .show(ui, |ui| {
                for (id, name) in &matches {
                    let on = sel.as_deref() == Some(id.as_str());
                    if ui.selectable_label(on, format!("{id} — {name}")).clicked() {
                        new_sel = Some(id.clone());
                    }
                }
                if matches.is_empty() {
                    let none_yet =
                        matches!(self.ui.cardigann_defs.as_ref(), Some(Ok(d)) if d.is_empty());
                    lbl(
                        ui,
                        if none_yet {
                            "No definitions synced yet — run a search to fetch them."
                        } else {
                            "No definition matches."
                        },
                        self.pal.sub,
                        12.0,
                    );
                }
            });
        if let Some(id) = new_sel {
            self.ui.cardigann_sel = Some(id);
        }
        let Some(sel) = self.ui.cardigann_sel.clone() else {
            lbl(
                ui,
                "Pick a definition above to edit its settings.",
                self.pal.sub,
                12.0,
            );
            return;
        };
        let Some((name, desc, settings, meta)) = self
            .ui
            .cardigann_defs
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|defs| {
                defs.iter().find(|d| d.id == sel).map(|d| {
                    let mut meta = Vec::new();
                    if !d.language.is_empty() {
                        meta.push(d.language.clone());
                    }
                    if !d.categories.is_empty() {
                        meta.push(d.categories.join(", "));
                    }
                    (
                        d.name.clone(),
                        d.description.clone(),
                        d.settings.clone(),
                        meta.join(" · "),
                    )
                })
            })
        else {
            return;
        };
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            lbl(ui, &format!("{name} ({sel})"), self.pal.text, 13.0);
            let mut enabled = !self.cfg.cardigann_disabled.iter().any(|i| i == &sel);
            if ui
                .checkbox(&mut enabled, "Enabled")
                .on_hover_text(
                    "Include this definition when the cardigann source searches all definitions",
                )
                .changed()
            {
                if enabled {
                    self.cfg.cardigann_disabled.retain(|i| i != &sel);
                } else if !self.cfg.cardigann_disabled.iter().any(|i| i == &sel) {
                    self.cfg.cardigann_disabled.push(sel.clone());
                    self.cfg.cardigann_disabled.sort();
                }
            }
        });
        if !meta.is_empty() {
            lbl(ui, &meta, self.pal.dim, 11.5);
        }
        if !desc.is_empty() {
            lbl(ui, &strip_html(&desc), self.pal.sub, 11.5);
        }
        ui.add_space(SP2);
        if settings.is_empty() {
            lbl(ui, "This definition has no settings.", self.pal.sub, 12.0);
        }
        for s in &settings {
            if s.kind == "info" {
                let info = strip_html(s.default.as_deref().unwrap_or(""));
                if !info.is_empty() {
                    lbl(ui, &format!("{}: {}", s.label, info), self.pal.sub, 11.5);
                }
                continue;
            }
            let cur = self
                .cfg
                .cardigann_config
                .get(&sel)
                .and_then(|m| m.get(&s.name))
                .cloned();
            let has_override = cur.is_some();
            let mut val = cur
                .clone()
                .unwrap_or_else(|| s.default.clone().unwrap_or_default());
            let mut set: Option<String> = None;
            let mut clear = false;
            ui.horizontal_wrapped(|ui| {
                lbl(ui, &s.label, self.pal.sub, 12.0);
                match s.kind.as_str() {
                    "checkbox" => {
                        let mut b = val == "true";
                        if ui.checkbox(&mut b, "").changed() {
                            val = b.to_string();
                            set = Some(val.clone());
                        }
                    }
                    "select" => {
                        let text = s.options.get(&val).cloned().unwrap_or_else(|| val.clone());
                        egui::ComboBox::from_id_salt(format!("cg_{}_{}", sel, s.name))
                            .selected_text(text)
                            .show_ui(ui, |ui| {
                                for (k, lab) in &s.options {
                                    if ui.selectable_label(val == *k, lab).clicked() && val != *k {
                                        val = k.clone();
                                        set = Some(val.clone());
                                    }
                                }
                            });
                    }
                    kind => {
                        let hint = s.default.clone().unwrap_or_default();
                        let resp = if kind == "password" {
                            ui.add(
                                egui::TextEdit::singleline(&mut val)
                                    .password(true)
                                    .desired_width(260.0)
                                    .hint_text(hint),
                            )
                        } else {
                            ui.add(
                                egui::TextEdit::singleline(&mut val)
                                    .desired_width(260.0)
                                    .hint_text(hint),
                            )
                        };
                        if resp.changed() {
                            set = Some(val.clone());
                        }
                    }
                }
                if has_override
                    && ui
                        .small_button("Reset")
                        .on_hover_text("Fall back to the definition default")
                        .clicked()
                {
                    clear = true;
                }
            });
            if clear {
                if let Some(m) = self.cfg.cardigann_config.get_mut(&sel) {
                    m.remove(&s.name);
                    if m.is_empty() {
                        self.cfg.cardigann_config.remove(&sel);
                    }
                }
            } else if let Some(v) = set {
                self.cfg
                    .cardigann_config
                    .entry(sel.clone())
                    .or_default()
                    .insert(s.name.clone(), v);
            }
        }
        ui.add_space(SP3);
        lbl(
            ui,
            "EXTRA LINKS (one per line, tried before the definition's own links)",
            self.pal.sub,
            12.0,
        );
        let mut links_text = self
            .cfg
            .cardigann_links
            .get(&sel)
            .map(|v| v.join("\n"))
            .unwrap_or_default();
        if ui
            .add(
                egui::TextEdit::multiline(&mut links_text)
                    .desired_width(ui.available_width().min(520.0))
                    .desired_rows(2)
                    .font(FontId::monospace(12.0))
                    .hint_text("http://127.0.0.1:3333/torznab"),
            )
            .changed()
        {
            let list: Vec<String> = links_text
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            if list.is_empty() {
                self.cfg.cardigann_links.remove(&sel);
            } else {
                self.cfg.cardigann_links.insert(sel.clone(), list);
            }
        }
        ui.add_space(SP2);
        let has_any = self.cfg.cardigann_config.contains_key(&sel);
        if ui
            .add_enabled(
                has_any,
                egui::Button::new(RichText::new("Reset settings to defaults").size(11.5)),
            )
            .on_hover_text("Remove every settings override for this definition")
            .clicked()
        {
            self.cfg.cardigann_config.remove(&sel);
        }
        ui.add_space(SP4);
        ui.separator();
        ui.add_space(SP2);
        lbl(ui, "CUSTOM DEFINITION YAML", self.pal.sub, 12.0);
        ui.add_space(SP1);
        lbl(
            ui,
            "Saved under ~/.config/torrentx/custom-definitions/<id>.yml and copied into the engine's definitions dir (id: must match the file id, type: public).",
            self.pal.sub,
            11.5,
        );
        let ids = crate::cardigann::custom_ids();
        if !ids.is_empty() {
            ui.horizontal_wrapped(|ui| {
                lbl(ui, "Saved:", self.pal.sub, 12.0);
                for id in &ids {
                    if ui
                        .small_button(id)
                        .on_hover_text("Load this custom definition into the editor")
                        .clicked()
                    {
                        self.ui.cg_custom_id = id.clone();
                        self.ui.cg_custom_yaml =
                            crate::cardigann::custom_yaml(id).unwrap_or_default();
                        self.ui.cg_custom_msg = None;
                    }
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            lbl(ui, "id", self.pal.sub, 12.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.ui.cg_custom_id)
                    .desired_width(200.0)
                    .hint_text("myindexer"),
            );
        });
        ui.add(
            egui::TextEdit::multiline(&mut self.ui.cg_custom_yaml)
                .desired_width(ui.available_width().min(620.0))
                .desired_rows(6)
                .font(FontId::monospace(11.5))
                .hint_text(
                    "id: myindexer\ntype: public\nlinks:\n  - https://example.org/\nsearch:\n  ...",
                ),
        );
        ui.add_space(SP2);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(egui::Button::new(
                    RichText::new("Save custom YAML").size(11.5),
                ))
                .on_hover_text("Validate and save this definition, then refresh the catalogue")
                .clicked()
            {
                let id = self.ui.cg_custom_id.trim().to_string();
                match crate::cardigann::save_custom(&id, &self.ui.cg_custom_yaml) {
                    Ok(()) => {
                        self.ui.cg_custom_msg =
                            Some((format!("saved custom definition '{id}'"), true));
                        self.ui.cardigann_defs = None;
                        self.ui.cardigann_filter.clear();
                        self.ui.cardigann_sel = Some(id);
                    }
                    Err(e) => self.ui.cg_custom_msg = Some((e, false)),
                }
            }
            let can_del = !self.ui.cg_custom_id.trim().is_empty()
                && crate::cardigann::custom_ids()
                    .iter()
                    .any(|i| i == self.ui.cg_custom_id.trim());
            if ui
                .add_enabled(
                    can_del,
                    egui::Button::new(RichText::new("Delete custom YAML").size(11.5)),
                )
                .on_hover_text("Remove this custom definition from disk")
                .clicked()
            {
                let id = self.ui.cg_custom_id.trim().to_string();
                match crate::cardigann::delete_custom(&id) {
                    Ok(()) => {
                        self.ui.cg_custom_msg =
                            Some((format!("deleted custom definition '{id}'"), true));
                        self.ui.cardigann_defs = None;
                        if self.ui.cardigann_sel.as_deref() == Some(id.as_str()) {
                            self.ui.cardigann_sel = None;
                        }
                        self.cfg.cardigann_disabled.retain(|i| i != &id);
                    }
                    Err(e) => self.ui.cg_custom_msg = Some((e, false)),
                }
            }
            if let Some((msg, ok)) = &self.ui.cg_custom_msg {
                let col = if *ok { self.pal.green } else { self.pal.red };
                lbl(ui, msg, col, 11.5);
            }
        });
    }

    /// One row-level "Test" button + inline result (green pass / red error).
    /// Only one check runs at a time; the result is truncated so a long error
    /// cannot push the Settings window wider.
    fn conn_test_ui(&mut self, ui: &mut egui::Ui, svc: Service) {
        let busy = self.conn.in_flight.is_some();
        let clicked = ui
            .add_enabled(
                !busy,
                egui::Button::new(RichText::new("Test").size(11.5)).min_size(egui::vec2(0.0, 25.0)),
            )
            .on_hover_text("Check this server connection now")
            .clicked();
        if clicked {
            let cfg = self.cfg.clone();
            self.conn.start(svc, cfg);
        }
        let status: Option<(String, Color32)> = if self.conn.in_flight == Some(svc) {
            Some(("testing…".to_string(), self.pal.dim))
        } else {
            let sig = svc.signature(&self.cfg);
            self.conn
                .results
                .get(&svc)
                .filter(|(s, _)| *s == sig)
                .map(|(_, res)| match res {
                    Ok(msg) => (msg.clone(), self.pal.green),
                    Err(e) => (e.clone(), self.pal.red),
                })
        };
        if let Some((mut text, col)) = status {
            if text.chars().count() > 110 {
                text = format!("{}…", text.chars().take(109).collect::<String>());
            }
            lbl(ui, &text, col, 11.5);
        }
    }

    /// Connection: Jackett URL + API key, timeout, RSS interval and player,
    /// plus the Start/Open Jackett actions.
    fn settings_connection(&mut self, ui: &mut egui::Ui) {
        // Sections read as headings over their controls (an inline
        // heading made every row start at a different x).
        lbl(ui, "QBITTORRENT", self.pal.sub, 12.0);
        ui.add_space(SP2);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(SP1);
            lbl(ui, "URL", self.pal.sub, 12.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg.qbittorrent_url)
                    .desired_width(ui.available_width().clamp(SETTINGS_URL_MIN, SETTINGS_URL_W))
                    .hint_text("http://localhost:8080")
                    .font(FontId::monospace(12.0)),
            )
            .on_hover_text("Leave empty to auto-detect a local qBittorrent");
            ui.add_space(SP3);
            lbl(ui, "User", self.pal.sub, 12.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg.qbittorrent_user)
                    .desired_width(90.0)
                    .font(FontId::monospace(12.0)),
            );
            ui.add_space(SP3);
            lbl(ui, "Password", self.pal.sub, 12.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg.qbittorrent_pass)
                    .desired_width(ui.available_width().clamp(SETTINGS_KEY_MIN, SETTINGS_KEY_W))
                    .password(!self.ui.key_vis)
                    .hint_text("optional")
                    .font(FontId::monospace(12.0)),
            )
            .on_hover_text(
                "qBittorrent password (leave empty for an unsecured or local-auth instance)",
            );
            if ui
                .small_button(if self.ui.key_vis { "hide" } else { "show" })
                .clicked()
            {
                self.ui.key_vis = !self.ui.key_vis;
            }
            ui.add_space(SP3);
            self.conn_test_ui(ui, Service::Qbittorrent);
        });
        // What the empty URL actually resolved to. Without this the user cannot
        // tell whether detection found anything — which is the whole feature.
        if self.cfg.qbittorrent_url.trim().is_empty() {
            ui.add_space(SP2);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(SP1);
                let (text, col) = match crate::qbittorrent::local() {
                    Some(l) if !l.enabled => (
                        "detected, but its Web UI is off — Tools → Options → Web UI".to_string(),
                        self.pal.red,
                    ),
                    // A key on a client that is not running is not "ready".
                    Some(l) if !crate::jackett::port_open_cached(l.port) => (
                        format!("detected http://localhost:{} — not running", l.port),
                        self.pal.yellow,
                    ),
                    Some(l) => {
                        let how = if l.api_key.is_some() {
                            "API key"
                        } else if !l.local_auth {
                            "localhost auth"
                        } else {
                            "user + password"
                        };
                        (
                            format!("detected http://localhost:{} — {how}", l.port),
                            self.pal.green,
                        )
                    }
                    None => ("no local qBittorrent found".to_string(), self.pal.sub),
                };
                lbl(ui, &text, col, 11.5);
            });
        }
        // Android only: the backup is a file in Download/, and it exists only
        // while the All-files grant does. Staying silent here means the user
        // finds out at the reinstall that costs them the key.
        #[cfg(target_os = "android")]
        {
            ui.add_space(SP4);
            lbl(ui, "CONFIG BACKUP", self.pal.sub, 12.0);
            ui.add_space(SP2);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(SP1);
                if crate::android_backup::is_granted_cached() {
                    lbl(
                        ui,
                        "backed up to Download/torrentx-config.json",
                        self.pal.green,
                        11.5,
                    );
                } else if ui
                    .small_button("not backed up — allow All files access")
                    .clicked()
                {
                    crate::android_backup::request_permission();
                }
            });
        }
        ui.add_space(SP4);

        lbl(ui, "CONNECTION", self.pal.sub, 12.0);
        ui.add_space(SP2);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(SP1);
            lbl(ui, "Jackett URL", self.pal.sub, 12.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg.jackett_url)
                    .desired_width(ui.available_width().clamp(SETTINGS_URL_MIN, SETTINGS_URL_W))
                    .font(FontId::monospace(12.0)),
            );
            ui.add_space(SP3);
            lbl(ui, "API Key", self.pal.sub, 12.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg.api_key)
                    .desired_width(ui.available_width().clamp(SETTINGS_KEY_MIN, SETTINGS_KEY_W))
                    .password(!self.ui.key_vis)
                    .hint_text("from Jackett dashboard (top-right)")
                    .font(FontId::monospace(12.0)),
            );
            if ui
                .small_button(if self.ui.key_vis { "hide" } else { "show" })
                .clicked()
            {
                self.ui.key_vis = !self.ui.key_vis;
            }
            ui.add_space(SP3);
            // Run a local Jackett instead of asking the user to install and
            // start one themselves. Not bundled: 48MB + GPL-2.0 against an
            // MIT 18MB app, and an AppImage payload is read-only.
            let have_bin = crate::jackett::find_bin().is_some();
            ui.horizontal(|ui| {
                let busy = crate::jackett::MANAGED_BUSY.load(std::sync::atomic::Ordering::SeqCst);
                let label = if busy {
                    "Starting Jackett…"
                } else if have_bin {
                    "Start Jackett"
                } else {
                    "Install Jackett (48 MB)"
                };
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(RichText::new(label).size(11.5))
                            .min_size(egui::vec2(0.0, 25.0)),
                    )
                    .on_hover_text(if have_bin {
                        "Starts the Jackett on this machine (localhost only)"
                    } else {
                        "Downloads Jackett once into ~/.local/share/torrentx"
                    })
                    .clicked()
                {
                    crate::jackett::start_local_async(
                        self.cfg.jackett_url.clone(),
                        self.cfg.api_key.clone(),
                    );
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("Open Jackett").size(11.5))
                            .min_size(egui::vec2(0.0, 25.0)),
                    )
                    .on_hover_text("Add or change indexers in Jackett's own page")
                    .clicked()
                {
                    let _ = crate::safe_open(self.cfg.jackett_url.clone());
                }
                ui.add_space(SP2);
                self.conn_test_ui(ui, Service::Jackett);
            });
            // Worker result: adopt the url/key, or report why not.
            let done = lock_or_recover(&crate::jackett::MANAGED).take();
            if let Some(res) = done {
                match res {
                    Ok((url, key)) => {
                        self.cfg.jackett_url = url;
                        if !key.is_empty() {
                            self.cfg.api_key = key;
                        }
                        let _ = save_cfg(&self.cfg);
                        self.toast(
                            "Jackett is running — add indexers, then search",
                            self.pal.green,
                        );
                    }
                    Err(e) => self.toast(&format!("Jackett: {e}"), self.pal.red),
                }
            }
        });

        // Prowlarr (optional): one row with both labels visible at any width.
        ui.add_space(SP3);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(SP1);
            lbl(ui, "Prowlarr URL", self.pal.sub, 12.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg.prowlarr_url)
                    .desired_width(ui.available_width().clamp(SETTINGS_URL_MIN, SETTINGS_URL_W))
                    .hint_text("http://localhost:9696")
                    .font(FontId::monospace(12.0)),
            )
            .on_hover_text(
                "Set the URL and key to search through Prowlarr instead of Jackett. \
                 RSS feeds use Prowlarr too when it is configured.",
            );
            ui.add_space(SP3);
            lbl(ui, "API Key", self.pal.sub, 12.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg.prowlarr_key)
                    .desired_width(ui.available_width().clamp(SETTINGS_KEY_MIN, SETTINGS_KEY_W))
                    .password(!self.ui.key_vis)
                    .hint_text("from Prowlarr Settings → API")
                    .font(FontId::monospace(12.0)),
            );
            ui.add_space(SP3);
            self.conn_test_ui(ui, Service::Prowlarr);
        });

        // Timeout, feed/watch refresh and the player share a row.
        ui.add_space(SP3);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(SP1);
            lbl(ui, "Timeout", self.pal.sub, 12.0);
            let te = ui
                .add(
                    egui::TextEdit::singleline(&mut self.ui.timeout_buf)
                        .desired_width(30.0)
                        .font(FontId::monospace(12.0)),
                )
                .on_hover_text(
                    "Per request, 5-120 s. An All search gives each indexer at most \
                     20 s — one slow tracker must not become the search duration.",
                );
            if te.lost_focus() {
                // Commit once, on focus loss: clamping every keystroke and
                // writing the result back into the buffer made "10"
                // impossible to type (it became 50).
                if let Ok(v) = self.ui.timeout_buf.trim().parse::<u64>() {
                    self.cfg.timeout_secs = v.clamp(5, 120);
                }
                self.ui.timeout_buf = self.cfg.timeout_secs.to_string();
            }
            lbl(ui, "s", self.pal.dim, 11.0);
            ui.add_space(SP3);
            lbl(ui, "Feed & watch refresh", self.pal.sub, 12.0);
            let rs_te = ui.add(
                egui::TextEdit::singleline(&mut self.ui.rss_secs_buf)
                    .desired_width(SETTINGS_SMALL_W)
                    .font(FontId::monospace(12.0))
                    .hint_text("600"),
            );
            if rs_te.lost_focus() {
                if let Ok(v) = self.ui.rss_secs_buf.trim().parse::<u64>() {
                    self.cfg.rss_refresh_secs = v.clamp(0, 86_400);
                }
                self.ui.rss_secs_buf = self.cfg.rss_refresh_secs.to_string();
            }
            lbl(ui, "s", self.pal.dim, 11.0);
            ui.add_space(SP1);
            ui.add(svg_image(SvgIcon::Info, ICON_SM, self.pal.dim))
                .on_hover_text(
                    "RSS feeds and saved-search watches: background refresh interval \
                     in seconds. 0 disables both.",
                );
            ui.add_space(SP3);
            lbl(ui, "PLAY WITH", self.pal.dim, 11.0);
            egui::ComboBox::from_id_salt("player_cb")
                .selected_text(self.cfg.player.clone())
                .width(64.0)
                .show_ui(ui, |ui| {
                    for p in crate::player::PLAYERS {
                        if ui
                            .selectable_value(&mut self.cfg.player, p.to_string(), p)
                            .changed()
                        {
                            let _ = save_cfg(&self.cfg);
                        }
                    }
                });
        });

        // TorrServer (optional): URL, optional Basic auth, playlist mode.
        ui.add_space(SP3);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(SP1);
            lbl(ui, "TorrServer URL", self.pal.sub, 12.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg.torrserver_url)
                    .desired_width(ui.available_width().clamp(SETTINGS_URL_MIN, SETTINGS_URL_W))
                    .hint_text("http://localhost:8090")
                    .font(FontId::monospace(12.0)),
            )
            .on_hover_text(
                "When set, Play adds the torrent to TorrServer and plays its HTTP \
                 stream (mpv/vlc still decode). Leave empty to keep webtorrent-cli.",
            );
            ui.add_space(SP3);
            lbl(ui, "User", self.pal.dim, 11.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg.torrserver_user)
                    .desired_width(80.0)
                    .hint_text("optional")
                    .font(FontId::monospace(12.0)),
            );
            ui.add_space(SP3);
            lbl(ui, "Password", self.pal.dim, 11.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg.torrserver_pass)
                    .desired_width(ui.available_width().clamp(SETTINGS_KEY_MIN, SETTINGS_KEY_W))
                    .password(!self.ui.key_vis)
                    .font(FontId::monospace(12.0)),
            );
            ui.add_space(SP3);
            let mut playlist = self.cfg.torrserver_playlist;
            let pl = ui.horizontal(|ui| {
                let changed = switch(ui, &mut playlist, &self.pal);
                ui.add_space(SP1);
                lbl(ui, "Playlist", self.pal.sub, 12.0);
                changed
            });
            pl.response
                .on_hover_text("Play every file in a multi-file torrent (TorrServer M3U).");
            if pl.inner {
                self.cfg.torrserver_playlist = playlist;
                let _ = save_cfg(&self.cfg);
            }
            ui.add_space(SP3);
            self.conn_test_ui(ui, Service::TorrServer);
        });
        // What the configured Jackett actually is — a wrong key or port shows
        // here instead of as a 401 on every search.
        ui.add_space(SP2);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(SP1);
            let (text, col) = match crate::jackett::local_status(&self.cfg) {
                Some((t, crate::jackett::Status::Ok)) => (t, self.pal.green),
                Some((t, crate::jackett::Status::Warn)) => (t, self.pal.yellow),
                Some((t, crate::jackett::Status::Bad)) => (t, self.pal.red),
                None => ("no local Jackett config found".to_string(), self.pal.sub),
            };
            lbl(ui, &text, col, 11.5);
        });
        ui.add_space(SP2);
    }

    /// Display: density, scale and page-size segments in a settings grid.
    fn settings_display(&mut self, ui: &mut egui::Ui) {
        lbl(ui, "DISPLAY", self.pal.sub, 12.0);
        ui.add_space(SP3);
        let pal = self.pal.clone();
        egui::Grid::new("settings_display_grid")
            .num_columns(2)
            .spacing([SP4, SP3])
            .show(ui, |ui| {
                lbl(ui, "Rows", pal.sub, 12.0);
                ui.horizontal_wrapped(|ui| {
                    for (l, h) in [
                        ("Compact", ROW_HEIGHT_COMPACT),
                        ("Normal", ROW_HEIGHT_NORMAL),
                        ("Roomy", ROW_HEIGHT_ROOMY),
                    ] {
                        let on = (self.cfg.row_height - h).abs() < 1.0;
                        if segment(ui, on, l, &pal).clicked() {
                            self.cfg.row_height = h;
                            let _ = save_cfg(&self.cfg);
                        }
                    }
                });
                ui.end_row();

                lbl(ui, "Scale", pal.sub, 12.0);
                ui.horizontal_wrapped(|ui| {
                    for (l, v) in [
                        ("80%", 0.8f32),
                        ("90%", 0.9),
                        ("100%", 1.0),
                        ("110%", 1.1),
                        ("125%", 1.25),
                        ("150%", 1.5),
                    ] {
                        let on = (self.cfg.ui_scale - v).abs() < 0.01;
                        if segment(ui, on, l, &pal)
                            .on_hover_text("Scales text, rows and icons together (Ctrl +/-)")
                            .clicked()
                        {
                            self.cfg.ui_scale = v;
                            let _ = save_cfg(&self.cfg);
                        }
                    }
                });
                ui.end_row();

                lbl(ui, "Page", pal.sub, 12.0);
                ui.horizontal_wrapped(|ui| {
                    for (l, ps) in [("25", 25usize), ("50", 50), ("100", 100), ("All", 0)] {
                        let on = self.cfg.page_size == ps;
                        if segment(ui, on, l, &pal).clicked() {
                            self.cfg.page_size = ps;
                            self.search.page = 0;
                            let _ = save_cfg(&self.cfg);
                        }
                    }
                });
                ui.end_row();
            });
    }

    /// Behaviour toggles: updates check, autostart, player, colour picker.
    fn settings_toggles(&mut self, ui: &mut egui::Ui) {
        // COSMIC-style rows: label on the left, switch on the right.
        let pal = self.pal.clone();
        if switch_row(
            ui,
            "Check for updates",
            "Check GitHub for a newer release at startup",
            &mut self.cfg.check_updates,
            &pal,
        ) {
            let _ = save_cfg(&self.cfg);
        }
        ui.add_space(SP3);
        // XDG autostart is a Linux mechanism. Elsewhere the control would
        // silently do nothing (macOS needs a LaunchAgent, Windows a
        // Startup-folder link), so it is absent rather than lying.
        #[cfg(target_os = "linux")]
        {
            let mut on = crate::autostart_on();
            if switch_row(
                ui,
                "Start at login",
                "Start TorrentX at login so RSS feeds keep polling",
                &mut on,
                &pal,
            ) {
                crate::set_autostart(!on);
            }
            ui.add_space(SP3);
        }
        if switch_row(
            ui,
            "Category bar",
            "Show category breakdown chips under the results",
            &mut self.cfg.show_cat_bar,
            &pal,
        ) {
            let _ = save_cfg(&self.cfg);
        }
        ui.add_space(SP4);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(SP1);
            // Custom accent color
            lbl(ui, "Accent color", self.pal.sub, 12.0);
            let cur = self
                .cfg
                .accent
                .map(|[r, g, b]| rgb(r, g, b))
                .unwrap_or(self.pal.accent);
            if ui
                .add(
                    egui::Button::new("")
                        .fill(cur)
                        .min_size(egui::vec2(48.0, 24.0))
                        .corner_radius(R_MD)
                        .stroke(Stroke::new(1.0_f32, self.pal.glass_hi)),
                )
                .on_hover_text("Custom accent color (overrides theme)")
                .clicked()
            {
                self.ui.show_color_picker = !self.ui.show_color_picker;
            }
            if self.cfg.accent.is_some() {
                ui.add_space(SP2);
                if ui
                    .add(
                        egui::Button::new(svg_image(SvgIcon::Close, ICON_SM, self.pal.sub))
                            .min_size(egui::vec2(18.0, 18.0))
                            .stroke(Stroke::new(1.0_f32, self.pal.border)),
                    )
                    .on_hover_text("Reset to theme accent")
                    .clicked()
                {
                    self.cfg.accent = None;
                    self.pal = Pal::from(&self.cfg.theme, None);
                    let _ = save_cfg(&self.cfg);
                }
            }
            // Color picker popup
            if self.ui.show_color_picker {
                let mut col: [f32; 3] = self
                    .cfg
                    .accent
                    .map(|[r, g, b]| [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0])
                    .unwrap_or([
                        self.pal.accent.r() as f32 / 255.0,
                        self.pal.accent.g() as f32 / 255.0,
                        self.pal.accent.b() as f32 / 255.0,
                    ]);
                let mut close = false;
                let frame = glass_window_frame(&self.pal);
                egui::Window::new("Accent color")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-30.0, 60.0))
                    .frame(frame)
                    .show(ui.ctx(), |ui| {
                        if ui.color_edit_button_rgb(&mut col).changed()
                            || ui
                                .add(egui::Slider::new(&mut col[2], 0.0..=1.0).text(""))
                                .changed()
                        {
                            self.cfg.accent = Some([
                                (col[0] * 255.0).round() as u8,
                                (col[1] * 255.0).round() as u8,
                                (col[2] * 255.0).round() as u8,
                            ]);
                            self.pal = Pal::from(&self.cfg.theme, self.cfg.accent);
                            // Persist on change, not only on "Done": closing
                            // the picker by switching tabs or the Settings
                            // toggle used to discard the colour.
                            let _ = save_cfg(&self.cfg);
                        }
                        ui.add_space(SP3);
                        if ui.button("Done").clicked() {
                            close = true;
                        }
                    });
                if close {
                    self.ui.show_color_picker = false;
                    let _ = save_cfg(&self.cfg);
                }
            }
        });
        ui.add_space(SP2);
    }

    /// Columns: visibility chips and the up/down reordering.
    fn settings_columns(&mut self, ui: &mut egui::Ui) {
        // Row 3 — Columns. The chips toggle visibility; the arrows move a
        // column, because `cfg.columns` drives the table. Name and Seeds stay
        // pinned: Name owns the row's full-cell click layer and Seeds anchors
        // the sort arrow, so only the other entries are movable.
        lbl(ui, "COLUMNS", self.pal.sub, 12.0);
        ui.add_space(SP2);
        let movable: Vec<usize> = self
            .cfg
            .columns
            .iter()
            .enumerate()
            .filter(|(_, k)| {
                !matches!(
                    TableCol::from_name(&k.name),
                    Some(TableCol::Name | TableCol::Seeds)
                )
            })
            .map(|(i, _)| i)
            .collect();
        let mut col_changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.add_space(SP1);
            for (pos, &i) in movable.iter().enumerate() {
                let Some(c) = TableCol::from_name(&self.cfg.columns[i].name) else {
                    continue;
                };
                let on = self.cfg.columns[i].shown;
                if segment(ui, on, c.label(), &self.pal).clicked() {
                    self.cfg.columns[i].shown = !on;
                    col_changed = true;
                }
                let arrow = |ui: &mut egui::Ui, icon: SvgIcon, live: bool| {
                    ui.add_enabled(
                        live,
                        egui::Button::image(svg_image(
                            icon,
                            11.0,
                            if live { self.pal.sub } else { self.pal.dim },
                        ))
                        .frame(false),
                    )
                    .clicked()
                };
                if arrow(ui, SvgIcon::ChevronLeft, pos > 0) {
                    self.cfg.columns.swap(i, movable[pos - 1]);
                    col_changed = true;
                }
                if arrow(ui, SvgIcon::ChevronRight, pos + 1 < movable.len()) {
                    self.cfg.columns.swap(i, movable[pos + 1]);
                    col_changed = true;
                }
                ui.add_space(SP1);
            }
            if col_changed {
                let _ = save_cfg(&self.cfg);
            }
        });
        ui.add_space(SP2);
    }

    /// Save: validates what will actually be stored, right-aligned.
    pub(crate) fn settings_save_row(&mut self, ui: &mut egui::Ui) {
        // Save button — right-aligned, with Close beside it in the sticky footer.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(MARGIN_DEFAULT);
            if ui
                .add(
                    egui::Button::new(RichText::new("Save").font(FontId::proportional(12.0)))
                        .with_class(button_theme::PRIMARY),
                )
                .on_hover_text("Validate URLs and save this configuration")
                .clicked()
            {
                // Validate what will actually be STORED: the validator trims,
                // so a padded URL used to pass validation and then fail every
                // request. Same for the API key.
                let fields = [
                    ("Jackett", self.cfg.jackett_url.as_str(), true),
                    ("Prowlarr", self.cfg.prowlarr_url.as_str(), false),
                    ("qBittorrent", self.cfg.qbittorrent_url.as_str(), false),
                    ("TorrServer", self.cfg.torrserver_url.as_str(), false),
                ];
                let mut trimmed = [String::new(), String::new(), String::new(), String::new()];
                let mut error: Option<String> = None;
                for (i, (label, url, required)) in fields.into_iter().enumerate() {
                    trimmed[i] = url.trim().to_string();
                    if !required && trimmed[i].is_empty() {
                        continue;
                    }
                    if let Some(err) = crate::jackett::validate_url(&trimmed[i]) {
                        error = Some(if required {
                            format!("Jackett URL invalid: {err}")
                        } else {
                            format!("{label} URL: {err}")
                        });
                        break;
                    }
                }
                if let Some(msg) = error {
                    self.toast(&msg, self.pal.red);
                } else {
                    // Only mutate after every field passes, so a failing
                    // TorrServer URL cannot leave earlier fields trimmed.
                    self.cfg.jackett_url = trimmed[0].clone();
                    self.cfg.prowlarr_url = trimmed[1].clone();
                    self.cfg.qbittorrent_url = trimmed[2].clone();
                    self.cfg.torrserver_url = trimmed[3].clone();
                    self.cfg.api_key = self.cfg.api_key.trim().to_string();
                    // Report the real outcome — the old code toasted success
                    // even when the write failed (read-only dir, full disk).
                    match save_cfg(&self.cfg) {
                        Ok(()) => self.toast("Settings saved", self.pal.green),
                        Err(e) => {
                            self.toast(&format!("Could not save settings: {e}"), self.pal.red)
                        }
                    }
                }
            }
            ui.add_space(SP2);
            if ui
                .add(
                    egui::Button::new(RichText::new("Close").font(FontId::proportional(12.0)))
                        .with_class(button_theme::OUTLINE),
                )
                .on_hover_text("Close Settings (Esc)")
                .clicked()
            {
                self.set_settings_open(false);
            }
        });
    }
}

// ─── Search tab ────────────────────────────────────────────────────────────

impl App {}

/// Crude tag stripper for Cardigann `description`/`info:` text (definitions
/// embed `<a href>`/`<b>` markup); not an HTML parser.
fn strip_html(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}
