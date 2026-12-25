// ─── Config ────────────────────────────────────────────────────────────────
use crate::rss::RssFeedConfig;
use crate::themes::Theme;
use serde::{Deserialize, Serialize};
use std::fs;
pub(crate) const ROW_HEIGHT_COMPACT: f32 = 32.0;
pub(crate) const ROW_HEIGHT_NORMAL: f32 = 44.0;
pub(crate) const ROW_HEIGHT_ROOMY: f32 = 56.0;

/// One results-table column, in display order (position in `Config::columns`).
/// `width: None` means the built-in width (Name also stretches into the
/// leftover space until it has one).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct ColState {
    pub(crate) name: String,
    #[serde(default = "default_true")]
    pub(crate) shown: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) width: Option<f32>,
}

#[derive(Serialize, Deserialize, Clone)]
// Struct-level default: a hand-written or test config may name only the fields it
// changes, and everything else comes from `Default for Config`.
#[serde(default)]
pub(crate) struct Config {
    pub(crate) jackett_url: String,
    pub(crate) api_key: String,
    /// Prowlarr base URL (e.g. `http://localhost:9696`). Non-empty replaces
    /// Jackett for the indexer list and searches; RSS stays on Jackett.
    #[serde(default)]
    pub(crate) prowlarr_url: String,
    /// Prowlarr API key (`X-Api-Key`).
    #[serde(default)]
    pub(crate) prowlarr_key: String,
    /// qBittorrent Web API root. Empty = the "Send to qBittorrent" action is
    /// hidden; it is the only client wired up (one stable HTTP API beats three).
    #[serde(default)]
    pub(crate) qbittorrent_url: String,
    #[serde(default = "default_qbt_user")]
    pub(crate) qbittorrent_user: String,
    #[serde(default)]
    pub(crate) qbittorrent_pass: String,
    pub(crate) history: Vec<String>,
    pub(crate) favorites: Vec<Favorite>,
    pub(crate) theme: Theme,
    pub(crate) timeout_secs: u64,
    /// Merge near-duplicate titles across trackers (the same release usually shows
    /// up from two indexers). ON by default: two identical rows waste a visit every
    /// time, and the merge keeps the best-seeded copy.
    #[serde(default = "default_true")]
    pub(crate) dedupe: bool,
    /// Consecutive connection failures per source, so a walled indexer does not
    /// get re-probed from scratch after every launch. Cleared per source on the
    /// first success.
    #[serde(default)]
    pub(crate) source_fails: std::collections::BTreeMap<String, u8>,
    /// Indexers the user switched off. A search fans out over every other
    /// configured indexer; the name is kept so the choice survives restarts.
    #[serde(default)]
    pub(crate) disabled_indexers: Vec<String>,
    pub(crate) page_size: usize,
    pub(crate) row_height: f32,
    pub(crate) font_size: f32,
    /// Whole-interface scale (text, rows, icons) applied as pixels-per-point.
    /// 1.0 = native. `font_size` alone left the chrome — tabs, chips, headers —
    /// at its fixed literals, so raising it made the body text collide with a
    /// toolbar that never grew.
    #[serde(default = "default_ui_scale")]
    pub(crate) ui_scale: f32,
    pub(crate) show_cat_bar: bool,
    #[serde(default)]
    pub(crate) rss_feeds: Vec<RssFeedConfig>,
    /// RSS auto-refresh interval in seconds (0 = never auto-refresh).
    #[serde(default = "default_rss_refresh")]
    pub(crate) rss_refresh_secs: u64,
    /// Saved searches ("watches"): query + category + a filter snapshot,
    /// polled in the background by `src/watch.rs`.
    #[serde(default)]
    pub(crate) watches: Vec<crate::watch::SavedWatch>,
    /// Monotonic id source for new watches (never reused after a delete).
    #[serde(default)]
    pub(crate) next_watch_id: u64,
    /// Custom accent color (RGB) overriding the theme default; None = theme default.
    #[serde(default)]
    pub(crate) accent: Option<[u8; 3]>,
    /// Quality filter chips (see `src/filters.rs`), persisted across launches.
    #[serde(default)]
    pub(crate) filter_res: Option<crate::filters::Res>,
    #[serde(default)]
    pub(crate) filter_hdr: bool,
    #[serde(default)]
    pub(crate) filter_x265: bool,
    /// The rest of the filter bar (text/seed/size/year/tracker/health),
    /// persisted as typed; `FilterQuery` parses them on read.
    #[serde(default)]
    pub(crate) filter_text: String,
    #[serde(default)]
    pub(crate) filter_seed: String,
    #[serde(default)]
    pub(crate) filter_size: String,
    #[serde(default)]
    pub(crate) filter_year: String,
    /// Downloads tab filter text (persisted; matches torrent name or state).
    #[serde(default)]
    pub(crate) downloads_filter: String,
    /// Downloads table sort column + direction (persisted; `None` = server order).
    #[serde(default)]
    pub(crate) downloads_sort_col: Option<crate::app::DlSort>,
    #[serde(default = "default_true")]
    pub(crate) downloads_sort_desc: bool,
    /// Results-table columns, left to right: the single store for order,
    /// visibility and dragged width (replaces col_order + col_widths + six
    /// col_* booleans; `parse_config` migrates an old file). Missing in an old
    /// file → the struct-level default (`Config::default().columns`).
    pub(crate) columns: Vec<ColState>,
    /// Android only: status-bar height in points, used when the platform
    /// reports no safe-area inset (egui-winit publishes those on iOS alone).
    /// Measured with `dumpsys window` on a 1080x2376 / density-480 phone, where
    /// the status bar is 120 px and the gesture strip 48 px (= 40 and 16 pt).
    /// Point values, so it needs no scaling: tune it to your phone's own
    /// status-bar height if the header still sits under the clock.
    #[serde(default = "default_android_inset_top")]
    pub(crate) android_inset_top: f32,
    /// Android only: gesture/navigation strip height in points (see above).
    #[serde(default = "default_android_inset_bottom")]
    pub(crate) android_inset_bottom: f32,
    /// Check GitHub for a newer release at startup (opt-out for privacy).
    #[serde(default = "default_true")]
    pub(crate) check_updates: bool,
    /// Player driven by direct play ("mpv" | "vlc"). Matched against
    /// `player::PLAYERS`; never interpolated into a command line.
    #[serde(default = "default_player")]
    pub(crate) player: String,
    /// TorrServer base URL, e.g. `http://localhost:8090`. Empty = the built-in
    /// webtorrent-cli streaming path. Set, and direct play adds the magnet to
    /// TorrServer and gives mpv/vlc the HTTP stream URL instead.
    #[serde(default)]
    pub(crate) torrserver_url: String,
    /// FlareSolverr base URL (e.g. `http://127.0.0.1:8191`). Empty = off. Set,
    /// Cardigann definitions marked `info_flaresolverr` retry through it when
    /// the direct request is a 403/Cloudflare challenge.
    #[serde(default)]
    pub(crate) flaresolverr_url: String,
    /// Extra links per Cardigann definition id, tried before the definition's
    /// own `links:` — e.g. `"magnetissimo": ["http://127.0.0.1:3333/torznab"]`
    /// to back that local DHT definition with a running bitmagnet.
    #[serde(default)]
    pub(crate) cardigann_links: std::collections::BTreeMap<String, Vec<String>>,
    /// Cardigann definition ids excluded from the `cardigann` source
    /// (per-definition enable/disable in Settings → Cardigann).
    #[serde(default)]
    pub(crate) cardigann_disabled: Vec<String>,
    /// Per-definition `settings:` overrides for Cardigann definitions
    /// (`def_id -> setting name -> value`), edited in Settings → Cardigann.
    #[serde(default)]
    pub(crate) cardigann_config:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    /// Optional HTTP Basic credentials for a TorrServer started with `-a`
    /// (`--httpauth` / `TS_HTTPAUTH=1`). Both empty = no auth header.
    #[serde(default)]
    pub(crate) torrserver_user: String,
    #[serde(default)]
    pub(crate) torrserver_pass: String,
    /// Ask TorrServer for an M3U playlist (`&m3u`) so the player advances to
    /// the next file in a multi-file torrent. Off = one file only.
    #[serde(default)]
    pub(crate) torrserver_playlist: bool,
    /// The query the box had last session. Prefilled on launch, never re-run
    /// automatically — a search costs a fan-out and the user may not want one.
    #[serde(default)]
    pub(crate) last_query: String,
    /// Tab shown at startup ("Search" | "Favorites" | "Rss" | "About").
    #[serde(default)]
    pub(crate) last_tab: Option<String>,
    /// Last window size [w, h], restored at startup.
    #[serde(default)]
    pub(crate) win_size: Option<[f32; 2]>,
    /// Anonymous per-install identifier (UUID v4), generated on first run.
    /// Handy when triaging bug reports; never sent anywhere by the app.
    #[serde(default)]
    pub(crate) install_id: String,
}

impl Config {
    /// Prowlarr replaces Jackett for the indexer list and searches when set.
    pub(crate) fn prowlarr_active(&self) -> bool {
        !self.prowlarr_url.trim().is_empty()
    }

    /// (base URL, API key) of the indexer server the fan-out talks to.
    pub(crate) fn server_creds(&self) -> (&str, &str) {
        if self.prowlarr_active() {
            (&self.prowlarr_url, &self.prowlarr_key)
        } else {
            (&self.jackett_url, &self.api_key)
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            jackett_url: "http://localhost:9117".into(),
            api_key: String::new(),
            prowlarr_url: String::new(),
            prowlarr_key: String::new(),
            qbittorrent_url: String::new(),
            qbittorrent_user: default_qbt_user(),
            qbittorrent_pass: String::new(),
            history: vec![],
            favorites: vec![],
            theme: Theme::TokyoNight,
            timeout_secs: 30,
            dedupe: true,
            source_fails: std::collections::BTreeMap::new(),
            disabled_indexers: Vec::new(),
            page_size: 50,
            row_height: ROW_HEIGHT_NORMAL,
            font_size: 14.0,
            ui_scale: 1.0,
            show_cat_bar: true,
            rss_feeds: vec![],
            rss_refresh_secs: default_rss_refresh(),
            watches: vec![],
            next_watch_id: 0,
            accent: None,
            filter_res: None,
            filter_hdr: false,
            filter_x265: false,
            filter_text: String::new(),
            filter_seed: String::new(),
            filter_size: String::new(),
            filter_year: String::new(),
            downloads_filter: String::new(),
            downloads_sort_col: None,
            downloads_sort_desc: true,
            columns: default_columns(),
            android_inset_top: default_android_inset_top(),
            android_inset_bottom: default_android_inset_bottom(),
            check_updates: true,
            player: default_player(),
            torrserver_url: String::new(),
            flaresolverr_url: String::new(),
            cardigann_links: Default::default(),
            cardigann_disabled: Vec::new(),
            cardigann_config: Default::default(),
            torrserver_user: String::new(),
            torrserver_pass: String::new(),
            torrserver_playlist: false,
            last_query: String::new(),
            last_tab: None,
            win_size: None,
            install_id: String::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct Favorite {
    pub(crate) title: String,
    pub(crate) magnet: Option<String>,
    pub(crate) link: Option<String>,
    pub(crate) tracker: Option<String>,
    pub(crate) size: Option<u64>,
    pub(crate) seeders: Option<u32>,
    #[serde(default)]
    pub(crate) saved_at: String,
}

/// Optional config-file override set by `--config <path>` (parsed in main()).
static CONFIG_OVERRIDE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Set when a config file existed but could not be parsed, so the UI can tell the
/// user their settings were reset and where the backup lives. stderr is invisible
/// in a GUI launch, and silently replacing a config loses favourites, history and
/// the API key.
pub(crate) static CONFIG_LOAD_WARNING: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub(crate) fn set_config_override(p: std::path::PathBuf) {
    let _ = CONFIG_OVERRIDE.set(p);
}

pub(crate) fn cfg_path() -> std::path::PathBuf {
    if let Some(p) = CONFIG_OVERRIDE.get() {
        return p.clone();
    }
    // Android has no XDG config dir, and the process cwd is "/" (unwritable),
    // so the config goes in the app's private storage instead.
    #[cfg(target_os = "android")]
    let base = crate::android_data_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    #[cfg(not(target_os = "android"))]
    let base = dirs::config_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    let d = base.join("torrentx");
    let _ = fs::create_dir_all(&d);
    d.join("config.json")
}

pub(crate) fn load_cfg() -> Config {
    let path = cfg_path();
    let backup = backup_path();
    let (raw, mut restored) = read_config_or_backup(&path, backup.as_deref());
    let mut c: Config = match &raw {
        Some(s) => match parse_config(s) {
            Ok(c) => c,
            Err(e) => {
                // Never silently destroy the user's settings. Keep a copy of the
                // unparseable file first, so favourites, history and the Jackett
                // API key stay recoverable, and leave a note for the UI.
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                // Append to the file name so the backup is recognisable as one of
                // THIS config: `with_extension` would replace ".json", producing
                // "config.corrupt-123" instead of "config.json.corrupt-123".
                let mut name = path
                    .file_name()
                    .unwrap_or_else(|| std::ffi::OsStr::new("config.json"))
                    .to_os_string();
                name.push(format!(".corrupt-{ts}"));
                let corrupt = path.with_file_name(name);
                eprintln!("torrentx: failed to parse {} ({e})", path.display());
                let kept = fs::copy(&path, &corrupt).is_ok();
                // Corrupt is not the same as absent: the backup beside it may
                // still hold the Jackett key, so try it before giving up.
                let from_backup = config_from_backup(backup.as_deref());
                let note = match (&from_backup, kept) {
                    (Some((b, _)), _) => {
                        format!("Settings unreadable — restored from {}", b.display())
                    }
                    (None, true) => {
                        format!(
                            "Settings unreadable — kept a backup at {}",
                            corrupt.display()
                        )
                    }
                    (None, false) => "Settings unreadable — using defaults".to_string(),
                };
                let _ = CONFIG_LOAD_WARNING.set(note);
                match from_backup {
                    Some((_, c)) => {
                        restored = true;
                        c
                    }
                    None => Config::default(),
                }
            }
        },
        None => {
            // Warn only for an explicit --config that's missing/unreadable, not
            // the normal first-run (no config yet) case.
            if CONFIG_OVERRIDE.get().is_some() {
                eprintln!(
                    "torrentx: config file {} not found; using defaults",
                    path.display()
                );
            }
            Config::default()
        }
    };
    // Restored from the backup: put it back where the app expects it, so the
    // next save does not start from defaults again.
    if restored {
        match &backup {
            Some(b) => eprintln!("torrentx: config unusable; restored from {}", b.display()),
            None => eprintln!("torrentx: config unusable; restored from Download/"),
        }
        let _ = save_to(&path, &c);
    }
    // Nothing to restore and no grant yet: ask once, so the *next* reinstall is
    // safe. The first save below writes a config, so this does not repeat.
    #[cfg(target_os = "android")]
    if !restored && raw.is_none() && !crate::android_backup::is_granted() {
        crate::android_backup::request_permission();
    }
    // Heal the stored columns: default when absent, missing ones appended,
    // widths clamped (an old build stretched Name to 1143; clamped once, on
    // load, so what is saved is what is drawn).
    c = heal_columns(c);
    // First run: mint the anonymous per-install ID and persist it.
    if c.install_id.is_empty() {
        c.install_id = new_install_id();
        let _ = save_cfg(&c);
    }
    c
}

/// 32 hex chars for the About panel's bug-report tag. `std`'s `RandomState` is
/// seeded from the OS, so this needs no `uuid` crate for one field.
fn new_install_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let seeded = |n: u64| {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(n);
        h.finish()
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let a = seeded(nanos ^ (std::process::id() as u64).rotate_left(32));
    format!("{a:016x}{:016x}", seeded(a))
}

/// Parse a config file, folding an old file's three column stores (col_order,
/// col_widths and the six col_* booleans) into `columns` so a saved layout is
/// kept across the schema change. Pure and testable.
pub(crate) fn parse_config(s: &str) -> Result<Config, serde_json::Error> {
    let mut v: serde_json::Value = serde_json::from_str(s)?;
    migrate_legacy_columns(&mut v);
    serde_json::from_value(v)
}

fn migrate_legacy_columns(v: &mut serde_json::Value) {
    let Some(o) = v.as_object_mut() else { return };
    if o.contains_key("columns") {
        return;
    }
    let order: Vec<String> = o
        .remove("col_order")
        .and_then(|x| serde_json::from_value(x).ok())
        .unwrap_or_default();
    let widths: std::collections::BTreeMap<String, f32> = o
        .remove("col_widths")
        .and_then(|x| serde_json::from_value(x).ok())
        .unwrap_or_default();
    // col_tracker, col_size, … ; a missing flag meant shown.
    let mut shown = std::collections::BTreeMap::new();
    for name in default_col_order() {
        let key = format!("col_{}", name.to_ascii_lowercase());
        shown.insert(
            name,
            o.remove(&key).and_then(|x| x.as_bool()).unwrap_or(true),
        );
    }
    if order.is_empty() && widths.is_empty() && shown.values().all(|&s| s) {
        return; // a fresh/partial config: the defaults apply
    }
    // Missing known columns are appended, as `heal_columns` would do — their
    // col_* flags still apply.
    let mut order = order;
    for name in default_col_order() {
        if !order.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            order.push(name);
        }
    }
    let cols: Vec<ColState> = order
        .into_iter()
        .map(|name| {
            let width = widths.get(&name.to_ascii_lowercase()).copied();
            let shown = shown.get(&name).copied().unwrap_or(true);
            ColState { name, shown, width }
        })
        .collect();
    if let Ok(cols) = serde_json::to_value(cols) {
        o.insert("columns".into(), cols);
    }
}

/// Heal stored columns (old configs, hand edits). Pure and testable.
///
/// An EMPTY list gets the default columns; a PARTIAL list gets the missing ones
/// appended (a column absent from the stored list could never be displayed
/// again — its Settings toggle would flip and nothing would appear). Unknown
/// and duplicate names are dropped and stored widths clamped to the drag range.
pub(crate) fn heal_columns(mut c: Config) -> Config {
    let known = default_col_order();
    if c.columns.is_empty() {
        c.columns = default_columns();
        return c;
    }
    for name in &known {
        if !c.columns.iter().any(|k| k.name.eq_ignore_ascii_case(name)) {
            c.columns.push(ColState {
                name: name.clone(),
                shown: true,
                width: None,
            });
        }
    }
    let mut seen = std::collections::HashSet::new();
    c.columns
        .retain(|k| known.iter().any(|n| n == &k.name) && seen.insert(k.name.clone()));
    for k in &mut c.columns {
        k.width = k.width.map(|w| clamp_col_width(&k.name, w));
    }
    c
}

/// All columns, in the default order, all shown, no stored widths.
pub(crate) fn default_columns() -> Vec<ColState> {
    default_col_order()
        .into_iter()
        .map(|name| ColState {
            name,
            shown: true,
            width: None,
        })
        .collect()
}

impl Config {
    /// Stored width for a column, if the user ever dragged its divider.
    pub(crate) fn col_width(&self, c: crate::jackett::TableCol) -> Option<f32> {
        self.columns
            .iter()
            .find(|k| k.name == c.label())
            .and_then(|k| k.width)
    }
}

/// The canonical column order, used as the default and to heal old configs.
pub(crate) fn default_col_order() -> Vec<String> {
    vec![
        "Name".into(),
        "Tracker".into(),
        "Size".into(),
        "Seeds".into(),
        "Leech".into(),
        "Ratio".into(),
        "Health".into(),
        "Date".into(),
    ]
}

/// Default RSS auto-refresh interval (10 minutes, in seconds).
pub(crate) const UI_SCALE_MIN: f32 = 0.8;
pub(crate) const UI_SCALE_MAX: f32 = 1.6;

/// Clamp a persisted column width to the drag range. A hand-edited config cannot
/// produce a NaN or a zero-width column, which egui_extras panics on when
/// `at_least` ends up above the width.
/// A stored width can never be narrower than the column's own readable width
/// (its header/values clip below that). Old configs that persisted the previous
/// 60/72 pt defaults are raised on load; drag-resizing has the same floor.
pub(crate) fn min_col_width(name: &str) -> f32 {
    crate::jackett::TableCol::from_name(name)
        .map(|c| c.width())
        .unwrap_or(60.0)
        .max(60.0)
}

pub(crate) fn clamp_col_width(name: &str, w: f32) -> f32 {
    if w.is_finite() {
        w.clamp(min_col_width(name), 900.0)
    } else {
        120.0
    }
}

/// Clamp + snap a scale to the 5% steps the slider and the shortcuts use.
pub(crate) fn clamp_scale(v: f32) -> f32 {
    if !v.is_finite() {
        return 1.0;
    }
    let snapped = (v.clamp(UI_SCALE_MIN, UI_SCALE_MAX) * 20.0).round() / 20.0;
    snapped.clamp(UI_SCALE_MIN, UI_SCALE_MAX)
}

fn default_ui_scale() -> f32 {
    1.0
}

fn default_qbt_user() -> String {
    "admin".to_string()
}

fn default_android_inset_top() -> f32 {
    40.0
}

fn default_android_inset_bottom() -> f32 {
    16.0
}

fn default_rss_refresh() -> u64 {
    600
}

fn default_true() -> bool {
    true
}

fn default_player() -> String {
    "mpv".into()
}

pub(crate) fn save_cfg(c: &Config) -> Result<(), String> {
    let r = save_to(&cfg_path(), c);
    if r.is_ok() {
        write_backup(c);
    }
    r
}

/// A second copy of the config, so losing the primary does not cost the Jackett
/// key. Desktop: beside the config, which a reinstall keeps. Android: `Download/`
/// via `android_backup`, which survives an uninstall — `Android/data/<pkg>` does
/// not, so there is no path to name here.
pub(crate) fn backup_path() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "android")]
    {
        None
    }
    #[cfg(not(target_os = "android"))]
    {
        cfg_path().parent().map(|d| d.join("config.backup.json"))
    }
}

/// The backup's config, when it parses. The primary being corrupt is the case
/// this exists for: a truncated write or a hand-edit typo must not cost the
/// Jackett key while a good copy sits beside it.
fn config_from_backup(backup: Option<&std::path::Path>) -> Option<(std::path::PathBuf, Config)> {
    let b = backup?;
    let s = fs::read_to_string(b).ok()?;
    let c = parse_config(&s).ok()?;
    Some((b.to_path_buf(), c))
}

/// Best effort: a failed backup must never fail the save that triggered it.
fn write_backup(c: &Config) {
    let Ok(j) = serde_json::to_string_pretty(c) else {
        return;
    };
    #[cfg(target_os = "android")]
    {
        let _ = crate::android_backup::save(&j);
    }
    #[cfg(not(target_os = "android"))]
    {
        let Some(p) = backup_path() else { return };
        if fs::write(&p, j).is_ok() {
            // Same secret as the config (the Jackett key) — keep it private.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o600));
            }
        }
    }
}

/// The bytes to parse: the config, else the backup. `true` means the backup was
/// used, so the caller should write it back to the primary path.
fn read_config_or_backup(
    path: &std::path::Path,
    backup: Option<&std::path::Path>,
) -> (Option<String>, bool) {
    if let Ok(s) = fs::read_to_string(path) {
        return (Some(s), false);
    }
    if let Some(b) = backup
        && let Ok(s) = fs::read_to_string(b)
    {
        return (Some(s), true);
    }
    #[cfg(target_os = "android")]
    if let Some(s) = crate::android_backup::load() {
        return (Some(s), true);
    }
    (None, false)
}

/// Durable atomic save: temp file, fsync, rename, fsync the directory. Split
/// from `save_cfg` so the durability behaviour is testable without the global
/// config path.
fn save_to(p: &std::path::Path, c: &Config) -> Result<(), String> {
    let j = serde_json::to_string_pretty(c).map_err(|e| format!("serialize config: {e}"))?;
    // Write a sibling temp file and rename over the config: a plain fs::write
    // truncates first, so an interrupted save (kill, power loss) would leave an
    // unparseable config behind — which used to be replaced by defaults.
    let tmp = crate::unique_tmp(p);
    // Write through a File so the bytes can be fsync'd BEFORE the rename: on a
    // crash the renamed name must never resolve to an empty file (ext4 with
    // data=writeback will do exactly that without the barrier), and the rename
    // itself is only durable once the directory is synced.
    let written = fs::File::create(&tmp).and_then(|mut f| {
        use std::io::Write;
        f.write_all(j.as_bytes())?;
        f.sync_all()
    });
    if let Err(e) = written {
        let msg = format!("write {}: {e}", tmp.display());
        eprintln!("torrentx: failed to save config: {msg}");
        return Err(msg);
    }
    // Config holds the Jackett API key — keep it private to this user.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    if let Err(e) = fs::rename(&tmp, p) {
        let _ = fs::remove_file(&tmp);
        let msg = format!("save {}: {e}", p.display());
        eprintln!("torrentx: failed to save config: {msg}");
        return Err(msg);
    }
    // Make the NAME durable, not just the contents. Best effort: a failure here
    // does not invalidate the saved config, it only weakens crash durability.
    #[cfg(unix)]
    if let Some(dir) = p.parent() {
        let _ = fs::File::open(dir).and_then(|d| d.sync_all());
    }
    Ok(())
}

#[cfg(test)]
mod col_width_tests {
    use super::*;

    /// Order, shown and width round-trip in one list; a config without it gets
    /// the defaults.
    #[test]
    fn columns_round_trip_and_a_config_without_them_still_parses() {
        let mut c = Config::default();
        c.columns
            .iter_mut()
            .find(|k| k.name == "Name")
            .unwrap()
            .width = Some(300.0);
        c.columns
            .iter_mut()
            .find(|k| k.name == "Tracker")
            .unwrap()
            .shown = false;
        c.columns.swap(1, 2);
        let json = serde_json::to_string(&c).unwrap();
        let back = parse_config(&json).unwrap();
        assert_eq!(back.columns, c.columns);

        let old: Config = serde_json::from_str(r#"{"jackett_url":"http://x"}"#).unwrap();
        assert_eq!(old.columns, default_columns());
    }

    /// A file written before `columns`: order from col_order, widths from
    /// col_widths (keyed by lowercase name), visibility from the col_* flags.
    /// Folding them into the one list must not lose any of the three.
    #[test]
    fn an_old_config_migrates_to_the_single_column_list() {
        let old = r#"{
            "col_order": ["Tracker", "Name", "Seeds", "Size"],
            "col_widths": {"name": 300.0, "seeds": 80.0},
            "col_tracker": true, "col_size": false, "col_leech": true,
            "col_ratio": true, "col_health": false, "col_date": true
        }"#;
        let c = heal_columns(parse_config(old).unwrap());
        assert_eq!(
            c.columns
                .iter()
                .map(|k| k.name.as_str())
                .collect::<Vec<_>>(),
            [
                "Tracker", "Name", "Seeds", "Size", "Leech", "Ratio", "Health", "Date"
            ]
        );
        let get = |n: &str| c.columns.iter().find(|k| k.name == n).unwrap();
        assert_eq!(get("Name").width, Some(300.0));
        // 80 pt was below the readable Seeds width; heal raises it.
        assert_eq!(get("Seeds").width, Some(84.0));
        assert_eq!(get("Tracker").width, None);
        assert!(!get("Size").shown);
        assert!(!get("Health").shown);
        assert!(get("Tracker").shown && get("Date").shown);
    }

    #[test]
    fn clamp_kills_non_finite_values_and_holds_the_range() {
        assert_eq!(clamp_col_width("Seeds", f32::NAN), 120.0);
        assert_eq!(clamp_col_width("Seeds", 5.0), 84.0);
        assert_eq!(clamp_col_width("Date", 60.0), 116.0);
        assert_eq!(clamp_col_width("Seeds", 2000.0), 900.0);
        assert_eq!(clamp_col_width("Seeds", 200.0), 200.0);
    }

    #[test]
    fn heal_raises_stale_narrow_column_widths() {
        let healed = heal_columns(Config {
            columns: vec![
                ColState {
                    name: "Seeds".into(),
                    shown: true,
                    width: Some(60.0),
                },
                ColState {
                    name: "Date".into(),
                    shown: true,
                    width: Some(60.0),
                },
            ],
            ..Config::default()
        });
        let w = |n: &str| {
            healed
                .columns
                .iter()
                .find(|c| c.name == n)
                .and_then(|c| c.width)
        };
        assert_eq!(w("Seeds"), Some(84.0));
        assert_eq!(w("Date"), Some(116.0));
    }
}

#[cfg(test)]
mod dedupe_default_tests {
    use super::*;

    /// The same release comes back from two indexers, so an off-by-default dedupe
    /// meant the table showed it twice on every search.
    #[test]
    fn a_fresh_config_dedupes_and_a_missing_field_means_on() {
        assert!(Config::default().dedupe, "new installs dedupe");
        assert!(default_true());
    }
}

#[cfg(test)]
mod scale_tests {
    use super::*;

    /// The slider and the Ctrl +/- shortcuts both go through this, so an out-of-
    /// range or NaN value can never reach pixels_per_point.
    #[test]
    fn ui_scale_clamps_and_snaps_to_five_percent() {
        assert_eq!(clamp_scale(1.0), 1.0);
        assert_eq!(clamp_scale(5.0), UI_SCALE_MAX);
        assert_eq!(clamp_scale(0.1), UI_SCALE_MIN);
        assert_eq!(clamp_scale(1.234), 1.25);
        assert_eq!(clamp_scale(f32::NAN), 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::{ColState, Config, default_col_order, heal_columns};

    /// The bug-report tag is 32 hex chars and two installs must not share one.
    #[test]
    fn install_id_is_32_hex_and_differs_per_call() {
        let a = super::new_install_id();
        let b = super::new_install_id();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()), "{a}");
        assert_ne!(a, b, "two calls minted the same install id");
    }

    /// The backup is what a reinstall leans on: a missing config must come back
    /// from it, and a present config must always win over a stale backup.
    #[test]
    fn a_missing_config_is_restored_from_the_backup() {
        use super::read_config_or_backup;

        let dir = std::env::temp_dir().join(format!("tx-cfg-bak-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let primary = dir.join("config.json");
        let backup = dir.join("config.backup.json");

        std::fs::write(&backup, r#"{"api_key":"FROM_BACKUP"}"#).unwrap();
        let (raw, restored) = read_config_or_backup(&primary, Some(&backup));
        assert!(restored, "the backup is used when the config is gone");
        assert!(raw.unwrap().contains("FROM_BACKUP"));

        std::fs::write(&primary, r#"{"api_key":"FROM_PRIMARY"}"#).unwrap();
        let (raw, restored) = read_config_or_backup(&primary, Some(&backup));
        assert!(!restored, "a present config always wins");
        assert!(raw.unwrap().contains("FROM_PRIMARY"));

        // No config and no backup is the normal first run, not an error.
        let (raw, restored) = read_config_or_backup(&dir.join("absent.json"), None);
        assert!(raw.is_none() && !restored);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A corrupt primary used to fall straight to defaults, throwing away the
    /// Jackett key even though `config.backup.json` held a good copy.
    #[test]
    fn a_corrupt_config_falls_back_to_the_backup() {
        use super::config_from_backup;

        let dir = std::env::temp_dir().join(format!("tx-cfg-corrupt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let backup = dir.join("config.backup.json");

        // No backup at all: nothing to fall back to.
        assert!(config_from_backup(Some(&backup)).is_none());

        // A backup that is itself unparseable is no better than none.
        std::fs::write(&backup, "{not json").unwrap();
        assert!(config_from_backup(Some(&backup)).is_none());

        // A good backup is used, and reports the path it came from.
        std::fs::write(&backup, r#"{"api_key":"FROM_BACKUP"}"#).unwrap();
        let (path, c) = config_from_backup(Some(&backup)).expect("good backup");
        assert_eq!(path, backup);
        assert_eq!(c.api_key, "FROM_BACKUP");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The config holds the API key and the user's favourites: a save must be
    /// all-or-nothing (temp + fsync + rename), private, and leave no debris.
    #[test]
    fn save_is_atomic_private_and_round_trips() {
        use super::{Config, save_to};

        let dir = std::env::temp_dir().join(format!("tx-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");

        let mut c = Config {
            api_key: "SECRET".to_string(),
            history: vec!["ubuntu".to_string()],
            ..Default::default()
        };
        save_to(&path, &c).expect("save");

        let text = std::fs::read_to_string(&path).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.api_key, "SECRET");
        assert_eq!(back.history, ["ubuntu"]);

        // No temp file left behind.
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n != "config.json")
            .collect();
        assert!(leftovers.is_empty(), "leftover files: {leftovers:?}");

        // The key is user-private.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "config mode is {mode:o}");
        }

        // A second save replaces the file rather than appending.
        c.history.push("debian".to_string());
        save_to(&path, &c).expect("resave");
        let back: Config = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back.history, ["ubuntu", "debian"]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn col(name: &str) -> ColState {
        ColState {
            name: name.into(),
            shown: true,
            width: None,
        }
    }
    fn names(c: &Config) -> Vec<&str> {
        c.columns.iter().map(|k| k.name.as_str()).collect()
    }

    #[test]
    fn heal_fills_empty_columns() {
        let mut c = Config::default();
        c.columns.clear();
        let healed = heal_columns(c);
        assert_eq!(names(&healed), default_col_order());
    }

    #[test]
    fn heal_preserves_custom_order_and_appends_missing() {
        // A stored list naming only some columns keeps its own prefix order and
        // gets the rest appended. Previously a partial list hid the unnamed columns
        // for good: their Settings toggles flipped and nothing ever appeared.
        let healed = heal_columns(Config {
            columns: vec![col("Seeds"), col("Name")],
            ..Config::default()
        });
        assert_eq!(&names(&healed)[..2], &["Seeds", "Name"]);
        assert_eq!(healed.columns.len(), default_col_order().len());
        for c in default_col_order() {
            assert!(
                names(&healed).contains(&c.as_str()),
                "{c} must stay reachable"
            );
        }
    }

    #[test]
    fn heal_drops_unknown_columns_and_duplicates() {
        let healed = heal_columns(Config {
            columns: vec![col("Name"), col("Nope"), col("Name"), col("Seeds")],
            ..Config::default()
        });
        assert_eq!(&names(&healed)[..2], &["Name", "Seeds"]);
        assert!(!names(&healed).contains(&"Nope"));
        assert_eq!(healed.columns.len(), default_col_order().len());
    }

    #[test]
    fn default_config_has_full_column_list() {
        assert_eq!(names(&Config::default()), default_col_order());
    }

    #[test]
    fn config_round_trips_new_fields() {
        let c = Config {
            check_updates: false,
            last_tab: Some("Rss".into()),
            last_query: "slow horses".into(),
            win_size: Some([1280.0, 720.0]),
            torrserver_url: "http://localhost:8090".into(),
            torrserver_user: "u".into(),
            torrserver_pass: "p".into(),
            torrserver_playlist: true,
            prowlarr_url: "http://localhost:9696".into(),
            prowlarr_key: "pl-key".into(),
            filter_res: Some(crate::filters::Res::Uhd),
            filter_hdr: true,
            filter_x265: true,
            filter_text: "dune".into(),
            filter_seed: "10".into(),
            filter_size: "4".into(),
            filter_year: "2020".into(),
            downloads_filter: "seeding".into(),
            downloads_sort_col: Some(crate::app::DlSort::Progress),
            downloads_sort_desc: false,
            ..Config::default()
        };
        let j = serde_json::to_string(&c).unwrap();
        let back: Config = serde_json::from_str(&j).unwrap();
        assert!(!back.check_updates);
        assert_eq!(back.last_tab.as_deref(), Some("Rss"));
        // The prefilled query must survive a save/load round trip, or launching
        // restores an empty box.
        assert_eq!(back.last_query, "slow horses");
        assert_eq!(back.win_size, Some([1280.0, 720.0]));
        assert_eq!(back.torrserver_url, "http://localhost:8090");
        assert_eq!(back.torrserver_user, "u");
        assert_eq!(back.torrserver_pass, "p");
        assert!(back.torrserver_playlist);
        assert_eq!(back.prowlarr_url, "http://localhost:9696");
        assert_eq!(back.prowlarr_key, "pl-key");
        assert_eq!(back.filter_res, Some(crate::filters::Res::Uhd));
        assert!(back.filter_hdr);
        assert!(back.filter_x265);
        assert_eq!(back.filter_text, "dune");
        assert_eq!(back.filter_seed, "10");
        assert_eq!(back.filter_size, "4");
        assert_eq!(back.filter_year, "2020");
        assert_eq!(back.downloads_filter, "seeding");
        assert_eq!(back.downloads_sort_col, Some(crate::app::DlSort::Progress));
        assert!(!back.downloads_sort_desc);
        assert!(back.prowlarr_active());
        assert_eq!(back.server_creds().0, "http://localhost:9696");
        let j = Config::default();
        assert!(j.watches.is_empty());
        assert_eq!(j.next_watch_id, 0);
        assert!(!j.prowlarr_active());
        assert_eq!(j.server_creds(), ("http://localhost:9117", ""));
    }

    #[test]
    fn config_defaults_apply_for_missing_fields() {
        // An old config file without the newer fields still loads cleanly.
        let old: Config =
            serde_json::from_str(r#"{"jackett_url":"http://x","api_key":"k","history":[],"favorites":[],"theme":"TokyoNight","timeout_secs":45,"dedupe":false,"page_size":50,"row_height":44.0,"font_size":14.0,"show_cat_bar":true,"col_tracker":true,"col_size":true,"col_leech":true,"col_ratio":true,"col_health":true,"col_date":true}"#).unwrap();
        assert!(old.check_updates); // serde default
        assert_eq!(old.player, "mpv"); // serde default
        assert_eq!(old.win_size, None);
        assert_eq!(old.last_tab, None);
        assert!(old.torrserver_url.is_empty());
        assert!(old.torrserver_user.is_empty());
        assert!(old.torrserver_pass.is_empty());
        assert!(!old.torrserver_playlist);
        assert!(old.prowlarr_url.is_empty());
        assert!(old.prowlarr_key.is_empty());
        assert_eq!(old.filter_res, None);
        assert!(!old.filter_hdr);
        assert!(!old.filter_x265);
        assert!(old.filter_text.is_empty());
        assert!(old.filter_seed.is_empty());
        assert!(old.filter_size.is_empty());
        assert!(old.filter_year.is_empty());
        assert!(old.downloads_filter.is_empty());
        assert_eq!(old.downloads_sort_col, None);
        assert!(old.downloads_sort_desc);
        assert!(old.watches.is_empty());
        assert_eq!(old.next_watch_id, 0);
    }

    /// A config written by an older build can name a column that no longer
    /// exists and omit the ones added since; healing must fix both without
    /// duplicating anything.
    #[test]
    fn heal_drops_unknown_columns_and_appends_missing_ones_once() {
        let c = Config {
            columns: vec![
                col("Tracker"),
                col("GoneColumn"),
                col("Tracker"),
                col("Seeds"),
            ],
            ..Default::default()
        };
        let healed = heal_columns(c);
        let known = default_col_order();

        assert!(
            !names(&healed).contains(&"GoneColumn"),
            "unknown column survived: {:?}",
            names(&healed)
        );
        let mut seen = std::collections::HashSet::new();
        for n in names(&healed) {
            assert!(seen.insert(n), "duplicate column {n}");
        }
        // Every known column is present exactly once.
        assert_eq!(healed.columns.len(), known.len());
        for k in &known {
            assert!(names(&healed).contains(&k.as_str()), "missing {k}");
        }
        // The user's surviving order is kept at the front.
        assert_eq!(names(&healed)[0], "Tracker");
        assert_eq!(names(&healed)[1], "Seeds");
    }

    /// A width saved by a build that stretched the Name column (1143) must load
    /// as the clamp, or the first drag of that divider jumps instead of tracking.
    #[test]
    fn stale_widths_load_inside_the_render_bounds() {
        let mut c = Config::default();
        for k in &mut c.columns {
            k.width = match k.name.as_str() {
                "Name" => Some(1143.4688),
                "Size" => Some(f32::NAN),
                _ => None,
            };
        }
        let healed = heal_columns(c);
        let get = |n: &str| healed.columns.iter().find(|k| k.name == n).unwrap();
        assert_eq!(get("Name").width, Some(900.0));
        assert_eq!(get("Size").width, Some(120.0));
    }
}
