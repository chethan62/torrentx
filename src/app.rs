// ─── App state and logic ───────────────────────────────────────────────────
// The App struct owns all UI + async state. This module holds the struct,
// its Default, and the pure logic methods (search, filtering, favorites,
// RSS refresh, theme). UI drawing lives in `ui.rs`; the eframe entry point
// lives in `main.rs`.

use crate::config::{Config, Favorite, save_cfg};
use crate::jackett::{
    SearchState, SortCol, SortDir, TorrentResult, dedupe_best_seeded, fmt_size, group_by_infohash,
    is_magnet, now_str, pub_date_key, pub_year, set_err, start_search, time_ago,
};
use crate::lock_or_recover;
use crate::rss::{FeedStatus, RssFeedConfig, RssItem, start_rss_fetch};
use crate::themes::{Pal, Theme, VisualTokens, tint};
use crate::ui::format::cat_col_on;
use crate::{csv_esc, csv_safe, jackett::Tab};

use eframe::egui::{self, Color32, Stroke, Visuals};
use std::fs;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Load the embedded CJK subsets so Japanese/Chinese (Han + kana) and Korean
/// (Hangul) torrent titles render instead of □□□□.
///
/// Two single-face subsets, not one merged file: the JP face keeps Japanese
/// glyph forms for Han, and the KR face supplies Hangul, which the JP face does
/// not contain at all (Noto ships one face per region). Both are embedded
/// (`include_bytes!`) because egui's ab_glyph cannot pick a face out of a system
/// `.ttc` collection. egui falls back per character in family order, so a
/// mixed-script title draws from both. Runs once.
/// The OFL notice for the embedded fonts. Compiled in as well as shipped in the
/// repo/AppImage: the licence must accompany the fonts wherever they go, and the
/// release artifacts are a bare binary and an AppImage. The About tab shows it
/// (OFL condition 2 — the notice must be viewable by the user).
pub(crate) const FONT_LICENSE: &str = include_str!("../assets/NotoSansCJKjp-subset.LICENSE.txt");

/// The ISC notice for the bundled Lucide icons. ISC requires the notice in all
/// copies, and the release artefacts are a bare binary and an AppImage, so it is
/// compiled in as well as shipped at usr/share/licenses/torrentx/Lucide-ISC.txt.
pub(crate) const ICON_LICENSE: &str = include_str!("../assets/Lucide.ISC.LICENSE.txt");

#[cfg(test)]
mod licence_tests {
    use super::{FONT_LICENSE, ICON_LICENSE};

    /// Both notices are `include_str!`ed, so a rename or an emptied file would
    /// otherwise only surface as a blank section in About.
    #[test]
    fn bundled_notices_are_embedded_with_their_terms() {
        assert!(ICON_LICENSE.contains("ISC License"), "icon notice missing");
        assert!(
            ICON_LICENSE.contains("lucide-static 1.61.0"),
            "icon notice lost its provenance line"
        );
        assert!(
            FONT_LICENSE.contains("SIL Open Font License"),
            "font notice missing"
        );
    }
}

pub(crate) fn load_cjk_fonts(ctx: &egui::Context) {
    use std::sync::OnceLock;
    static LOADED: OnceLock<bool> = OnceLock::new();
    if LOADED.get().is_some() {
        return;
    }
    let jp: &'static [u8] = include_bytes!("../assets/NotoSansCJKjp-subset.otf");
    let kr: &'static [u8] = include_bytes!("../assets/NotoSansKR-subset.otf");
    let mut fonts = egui::FontDefinitions::default();
    fonts
        .font_data
        .insert("cjk".to_owned(), egui::FontData::from_static(jp).into());
    fonts
        .font_data
        .insert("hangul".to_owned(), egui::FontData::from_static(kr).into());
    // NOTE: Phosphor.ttf removed — all icons are Lucide SVG (no font glyphs).
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        if let Some(list) = fonts.families.get_mut(&family) {
            for name in ["cjk", "hangul"] {
                if !list.iter().any(|f| f == name) {
                    list.push(name.to_owned());
                }
            }
        }
    }
    ctx.set_fonts(fonts);
    let _ = LOADED.set(true);
}

/// A transient toast notification (message + color + ttl in seconds).
#[derive(Clone)]
pub(crate) struct Toast {
    pub(crate) msg: String,
    pub(crate) ttl: f32,
    pub(crate) col: Color32,
    pub(crate) anim_progress: f32, // 0.0 = hidden, 1.0 = fully visible
}

/// The filtered+sorted result set for one frame. Computed once in the main
/// loop and passed down to every drawer/handler that needs results.
pub(crate) struct ResultsView {
    /// Number of raw (unfiltered) results.
    pub(crate) raw_total: usize,
    /// Filtered + sorted rows, shared with `ViewCache` so an unchanged frame
    /// hands out the same allocation instead of rebuilding it.
    pub(crate) sorted: Arc<Vec<TorrentResult>>,
}

/// Memoises one filtered+sorted view. The key covers the filters, the sort, the
/// page size and the identity of the result set, so a cache hit is only possible
/// when the visible rows would be identical.
#[derive(Default)]
pub(crate) struct ViewCache {
    key: Option<u64>,
    /// The result set the cached rows were built from. Held (not just its
    /// address) so the allocation cannot be freed and reused — a recycled
    /// pointer would make a different result set look like a cache hit.
    input: Option<Arc<Vec<TorrentResult>>>,
    rows: Arc<Vec<TorrentResult>>,
}

impl ViewCache {
    /// Cached rows for this input + key, running `build` only on a miss.
    pub(crate) fn get(
        &mut self,
        key: u64,
        input: &Arc<Vec<TorrentResult>>,
        build: impl FnOnce() -> Vec<TorrentResult>,
    ) -> Arc<Vec<TorrentResult>> {
        let hit = self.key == Some(key)
            && self
                .input
                .as_ref()
                .is_some_and(|prev| Arc::ptr_eq(prev, input));
        if !hit {
            self.rows = Arc::new(build());
            self.key = Some(key);
            self.input = Some(Arc::clone(input));
        }
        Arc::clone(&self.rows)
    }
}

/// The main application state: config + theme, then four focused sub-structs
/// (search, network, ui, rss). Each sub-struct groups the fields that change
/// together so individual UI/logic modules can borrow only their slice.
pub(crate) struct App {
    pub(crate) cfg: Config,
    /// The window's own pixels-per-point, captured on the first frame. The UI
    /// scale multiplies THIS, never the live value — feeding `pixels_per_point()`
    /// back into `set_pixels_per_point` compounds every frame.
    pub(crate) base_ppp: f32,
    pub(crate) pal: Pal,
    pub(crate) tokens: VisualTokens,
    pub(crate) search: SearchUi,
    pub(crate) view_cache: ViewCache,
    pub(crate) net: NetState,
    pub(crate) ui: UiState,
    pub(crate) rss: RssUi,
    pub(crate) watch: WatchUi,
    pub(crate) conn: ConnUi,
    pub(crate) downloads: DownloadsUi,
}

impl Drop for App {
    fn drop(&mut self) {
        // The window closed (or the tray asked to quit, or SIGTERM arrived)
        // before the 400 ms filter-save debounce fired: flush, never drop it.
        self.flush_pending_filter();
    }
}

/// Search + filter + sort + results + pagination state.
/// The result filters as parsed values. Built once per frame from `SearchUi`
/// and consumed by the pure predicate below, so the filtering rules can be
/// tested without an `App` (which needs a live egui context).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct FilterQuery {
    pub(crate) min_seed: u32,
    pub(crate) max_bytes: u64,
    pub(crate) min_year: u32,
    pub(crate) text: String,
    pub(crate) res: Option<crate::filters::Res>,
    pub(crate) hdr: bool,
    pub(crate) x265: bool,
}

/// `Max GB` to bytes without truncating the fractional GB first (`0.5` used to
/// become 0 bytes = no limit; `1.5` became 1 GB). Invalid/negative input means
/// no limit.
fn max_bytes_from_gb(s: &str) -> u64 {
    let gb: f64 = s.trim().parse::<f64>().unwrap_or(0.0).max(0.0);
    (gb * 1_073_741_824.0) as u64
}

impl FilterQuery {
    pub(crate) fn from_search(_s: &SearchUi, c: &Config) -> Self {
        Self {
            min_seed: c.filter_seed.trim().parse().unwrap_or(0),
            max_bytes: max_bytes_from_gb(&c.filter_size),
            min_year: c.filter_year.trim().parse().unwrap_or(0),
            text: c.filter_text.to_lowercase(),
            res: c.filter_res,
            hdr: c.filter_hdr,
            x265: c.filter_x265,
        }
    }

    /// No filter active — every row passes. Used as the serde default for a
    /// watch snapshot and by tests; the app builds live queries from Config.
    pub(crate) fn none() -> Self {
        Self {
            min_seed: 0,
            max_bytes: 0,
            min_year: 0,
            text: String::new(),
            res: None,
            hdr: false,
            x265: false,
        }
    }
}

impl Default for FilterQuery {
    fn default() -> Self {
        Self::none()
    }
}

/// Does one row survive the filters? Pure.
pub(crate) fn matches_filters(r: &TorrentResult, q: &FilterQuery) -> bool {
    let s = r.seeders.unwrap_or(0);
    if s < q.min_seed {
        return false;
    }
    if q.max_bytes > 0 && r.size.unwrap_or(0) > q.max_bytes {
        return false;
    }
    if q.min_year > 0 && r.publish_date.as_deref().map(pub_year).unwrap_or(0) < q.min_year {
        return false;
    }
    if !q.text.is_empty() {
        let hay = format!(
            "{} {} {}",
            r.title.to_lowercase(),
            r.tracker.as_deref().unwrap_or("").to_lowercase(),
            r.category_desc.as_deref().unwrap_or("").to_lowercase()
        );
        if !hay.contains(&q.text) {
            return false;
        }
    }
    if q.res.is_some() || q.hdr || q.x265 {
        let t = crate::filters::classify(&r.title);
        if q.res.is_some() && t.res != q.res {
            return false;
        }
        if q.hdr && !t.hdr {
            return false;
        }
        if q.x265 && t.codec != Some(crate::filters::Codec::X265) {
            return false;
        }
    }
    true
}

/// Sort in place. Descending for every column, reversed for `Asc`; dates compare
/// by parsed time (RFC 2822 strings do not sort lexically). Pure.
pub(crate) fn sort_rows(rows: &mut [TorrentResult], col: &SortCol, dir: &SortDir) {
    rows.sort_by(|a, b| {
        let c = match col {
            SortCol::Seeds => b.seeders.unwrap_or(0).cmp(&a.seeders.unwrap_or(0)),
            SortCol::Leech => b.peers.unwrap_or(0).cmp(&a.peers.unwrap_or(0)),
            SortCol::Ratio => {
                let r = |x: &TorrentResult| {
                    let s = x.seeders.unwrap_or(0) as f64;
                    let l = x.peers.unwrap_or(0) as f64;
                    if l > 0.0 { s / l } else { f64::INFINITY }
                };
                r(b).partial_cmp(&r(a)).unwrap_or(std::cmp::Ordering::Equal)
            }
            SortCol::Size => b.size.unwrap_or(0).cmp(&a.size.unwrap_or(0)),
            SortCol::Name => b.title.to_lowercase().cmp(&a.title.to_lowercase()),
            SortCol::Tracker => b
                .tracker
                .as_deref()
                .unwrap_or("")
                .to_lowercase()
                .cmp(&a.tracker.as_deref().unwrap_or("").to_lowercase()),
            SortCol::Date => pub_date_key(b.publish_date.as_deref().unwrap_or(""))
                .cmp(&pub_date_key(a.publish_date.as_deref().unwrap_or(""))),
        };
        if *dir == SortDir::Asc { c.reverse() } else { c }
    });
}

/// Page count for `n` rows. `page_size == 0` means "All" (one page), and an
/// empty result set is still one (empty) page.
pub(crate) fn page_count(n: usize, page_size: usize) -> usize {
    if page_size == 0 || n == 0 {
        return 1;
    }
    n.div_ceil(page_size)
}

/// Half-open slice bounds for `page`, clamped so a stale page index after a
/// filter change yields an empty slice instead of a panic.
pub(crate) fn page_bounds(n: usize, page_size: usize, page: usize) -> (usize, usize) {
    if page_size == 0 {
        return (0, n);
    }
    let s = page.saturating_mul(page_size);
    if s >= n {
        return (0, 0);
    }
    (s, s.saturating_add(page_size).min(n))
}

#[cfg(test)]
mod view_tests {
    use super::*;

    fn row(
        title: &str,
        tracker: &str,
        seeds: u32,
        peers: u32,
        size: u64,
        date: &str,
        cat: &str,
    ) -> TorrentResult {
        TorrentResult {
            title: title.to_string(),
            tracker: Some(tracker.to_string()),
            category_desc: Some(cat.to_string()),
            size: Some(size),
            seeders: Some(seeds),
            peers: Some(peers),
            publish_date: Some(date.to_string()),
            magnet_uri: Some(format!("magnet:?xt=urn:btih:{}", "a".repeat(40))),
            link: None,
            details: None,
            also_on: Vec::new(),
        }
    }

    fn gb(n: u64) -> u64 {
        n * 1_073_741_824
    }

    #[test]
    fn filters_apply_each_field_and_combine() {
        let rows = [
            row(
                "Sintel 1080p",
                "The Pirate Bay",
                900,
                10,
                gb(4),
                "2026-09-14T00:00:00Z",
                "Movies",
            ),
            row(
                "Sintel 720p",
                "1337x",
                40,
                2,
                gb(1),
                "Mon, 07 May 2018 00:00:00 +0000",
                "Movies",
            ),
            row(
                "Ubuntu ISO",
                "YTS",
                0,
                0,
                gb(9),
                "2019-01-02T00:00:00Z",
                "Software",
            ),
        ];

        let mut q = FilterQuery::none();
        assert_eq!(rows.iter().filter(|r| matches_filters(r, &q)).count(), 3);

        q.min_seed = 41; // drops the 40- and 0-seed rows
        assert_eq!(rows.iter().filter(|r| matches_filters(r, &q)).count(), 1);

        q = FilterQuery::none();
        q.max_bytes = gb(2); // only the 1 GB row survives
        let got: Vec<_> = rows.iter().filter(|r| matches_filters(r, &q)).collect();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].title, "Sintel 720p");

        q = FilterQuery::none();
        q.min_year = 2020; // RFC 2822 and ISO dates both parse
        let got: Vec<_> = rows.iter().filter(|r| matches_filters(r, &q)).collect();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].title, "Sintel 1080p");

        q = FilterQuery::none();
        q.text = "software".into(); // matches category_desc, not just the title
        assert_eq!(rows.iter().filter(|r| matches_filters(r, &q)).count(), 1);
    }

    /// The persisted filter-bar strings parse into the same FilterQuery the
    /// session fields used to produce.
    #[test]
    fn filter_query_parses_the_persisted_config_fields() {
        let cfg = Config {
            filter_text: "Dune".into(),
            filter_seed: "10".into(),
            filter_size: "4".into(),
            filter_year: "2020".into(),
            filter_res: Some(crate::filters::Res::Uhd),
            filter_hdr: true,
            filter_x265: true,
            ..Config::default()
        };
        let q = FilterQuery::from_search(&SearchUi::default(), &cfg);
        assert_eq!(q.text, "dune");
        assert_eq!(q.min_seed, 10);
        assert_eq!(q.max_bytes, 4 * 1_073_741_824);
        assert_eq!(q.min_year, 2020);
        assert_eq!(q.res, Some(crate::filters::Res::Uhd));
        assert!(q.hdr && q.x265);
        // Empty strings = no filter, exactly like the old default session state.
        let none = FilterQuery::from_search(&SearchUi::default(), &Config::default());
        assert_eq!(none.text, "");
        assert_eq!(none.min_seed, 0);
        assert_eq!(none.max_bytes, 0);
        assert_eq!(none.min_year, 0);
        assert_eq!(none.res, None);
        assert!(!none.hdr && !none.x265);
    }

    #[test]
    fn quality_chips_filter_by_release_tags() {
        let rows = [
            row(
                "Film 2024 2160p HDR x265-GRP",
                "A",
                10,
                0,
                gb(5),
                "2026-01-01T00:00:00Z",
                "Movies",
            ),
            row(
                "Film 2024 1080p WEB-DL x264-GRP",
                "B",
                10,
                0,
                gb(2),
                "2026-01-01T00:00:00Z",
                "Movies",
            ),
            row(
                "Film 2024 720p HDTV x265-GRP",
                "C",
                10,
                0,
                gb(1),
                "2026-01-01T00:00:00Z",
                "Movies",
            ),
        ];
        let count = |q: &FilterQuery| rows.iter().filter(|r| matches_filters(r, q)).count();

        let mut q = FilterQuery::none();
        q.res = Some(crate::filters::Res::Uhd);
        assert_eq!(count(&q), 1);
        q.res = None;
        q.hdr = true;
        assert_eq!(count(&q), 1);
        q.hdr = false;
        q.x265 = true;
        assert_eq!(count(&q), 2); // 2160p HDR and 720p both say x265
        q.res = Some(crate::filters::Res::Fhd);
        assert_eq!(count(&q), 0); // chips AND together; the 1080p row is x264
    }

    #[test]
    fn max_size_filter_keeps_fractional_gigabytes() {
        assert_eq!(max_bytes_from_gb("0.5"), 536_870_912);
        assert_eq!(max_bytes_from_gb("1.5"), 1_610_612_736);
        assert_eq!(max_bytes_from_gb(" 2 "), 2_147_483_648);
        assert_eq!(max_bytes_from_gb("0"), 0);
        assert_eq!(max_bytes_from_gb(""), 0);
        assert_eq!(max_bytes_from_gb("abc"), 0);
        assert_eq!(max_bytes_from_gb("-1"), 0);
    }

    #[test]
    fn sort_orders_by_column_and_direction() {
        let mut rows = vec![
            row(
                "beta 2020",
                "TrackerB",
                10,
                0,
                gb(1),
                "12 Apr 2018",
                "Movies",
            ),
            row(
                "Alpha 2021",
                "TrackerA",
                500,
                50,
                gb(4),
                "07 May 2018",
                "Movies",
            ),
            row(
                "gamma 2019",
                "TrackerC",
                100,
                10,
                gb(2),
                "2026-01-01T00:00:00Z",
                "Movies",
            ),
        ];

        sort_rows(&mut rows, &SortCol::Seeds, &SortDir::Desc);
        assert_eq!(rows[0].seeders, Some(500));
        sort_rows(&mut rows, &SortCol::Seeds, &SortDir::Asc);
        assert_eq!(rows[0].seeders, Some(10));

        // Dates compare by parsed time: 07 May 2018 is newer than 12 Apr 2018.
        sort_rows(&mut rows, &SortCol::Date, &SortDir::Desc);
        assert_eq!(
            rows[0].publish_date.as_deref(),
            Some("2026-01-01T00:00:00Z")
        );
        assert_eq!(rows[1].publish_date.as_deref(), Some("07 May 2018"));
        assert_eq!(rows[2].publish_date.as_deref(), Some("12 Apr 2018"));

        // Name sort is case-insensitive.
        sort_rows(&mut rows, &SortCol::Name, &SortDir::Asc);
        assert_eq!(rows[0].title, "Alpha 2021");

        // Ratio with zero leechers is infinite, so it sorts first descending.
        sort_rows(&mut rows, &SortCol::Ratio, &SortDir::Desc);
        assert_eq!(rows[0].title, "beta 2020");
    }

    /// Not an assertion — a measurement, run with `--nocapture`:
    /// `cargo test --bin torrentx bench_view -- --nocapture --ignored`
    #[test]
    #[ignore]
    fn bench_view() {
        for n in [178usize, 1000, 5000] {
            let rows: Vec<_> = (0..n)
                .map(|i| {
                    row(
                        &format!("Sintel 2010 cut {i:04} 1080p BluRay x264 DTS-HD MA 5.1"),
                        ["The Pirate Bay", "1337x", "YTS"][i % 3],
                        (i % 900) as u32,
                        (i % 30) as u32,
                        gb(1 + (i % 8) as u64),
                        "2026-09-14T00:00:00Z",
                        "Movies/HD",
                    )
                })
                .collect();
            let q = FilterQuery::none();
            let iters = 50;
            let t = std::time::Instant::now();
            let mut total = 0usize;
            for _ in 0..iters {
                let mut out: Vec<_> = rows
                    .iter()
                    .filter(|r| matches_filters(r, &q))
                    .cloned()
                    .collect();
                sort_rows(&mut out, &SortCol::Seeds, &SortDir::Desc);
                total += out.len();
            }
            let per = t.elapsed().as_secs_f64() * 1000.0 / iters as f64;
            println!(
                "{n:>5} rows: {per:.3} ms per view ({} rows kept)",
                total / iters
            );
        }
    }

    #[test]
    fn view_cache_rebuilds_only_when_the_key_changes() {
        let mut cache = ViewCache::default();
        let mut builds = 0;
        let set1 = Arc::new(vec![row(
            "a",
            "t",
            1,
            0,
            gb(1),
            "2026-01-01T00:00:00Z",
            "Movies",
        )]);
        let set2 = Arc::new(vec![row(
            "b",
            "t",
            2,
            0,
            gb(1),
            "2026-01-01T00:00:00Z",
            "Movies",
        )]);

        let a = cache.get(7, &set1, || {
            builds += 1;
            vec![row("a", "t", 1, 0, gb(1), "2026-01-01T00:00:00Z", "Movies")]
        });
        let b = cache.get(7, &set1, || {
            builds += 1;
            vec![row("x", "t", 9, 0, gb(1), "2026-01-01T00:00:00Z", "Movies")]
        });
        assert_eq!(builds, 1, "same key + same result set must not rebuild");
        assert!(Arc::ptr_eq(&a, &b), "hit returns the same allocation");
        assert_eq!(b[0].title, "a");

        // Same key, different result set: a new search whose row count happens
        // to match must still rebuild (this is the stale-view bug).
        let c = cache.get(7, &set2, || {
            builds += 1;
            vec![row("b", "t", 2, 0, gb(1), "2026-01-01T00:00:00Z", "Movies")]
        });
        assert_eq!(builds, 2, "a different result set rebuilds");
        assert_eq!(c[0].title, "b");
        assert!(!Arc::ptr_eq(&b, &c));

        let d = cache.get(8, &set2, || {
            builds += 1;
            vec![row("c", "t", 3, 0, gb(1), "2026-01-01T00:00:00Z", "Movies")]
        });
        assert_eq!(builds, 3, "a new key rebuilds");
        assert_eq!(d[0].title, "c");
    }

    #[test]
    fn paging_bounds_cover_all_and_empty_cases() {
        assert_eq!(page_count(0, 25), 1, "empty result set is one page");
        assert_eq!(page_count(25, 25), 1);
        assert_eq!(page_count(26, 25), 2);
        assert_eq!(page_count(30, 0), 1, "page_size 0 means All");
        assert_eq!(page_count(1000, 100), 10);

        assert_eq!(page_bounds(30, 0, 0), (0, 30), "All shows everything");
        assert_eq!(page_bounds(30, 25, 0), (0, 25));
        assert_eq!(page_bounds(30, 25, 1), (25, 30), "last page is partial");
        assert_eq!(page_bounds(30, 25, 2), (0, 0), "stale page index is empty");
        assert_eq!(page_bounds(0, 25, 0), (0, 0));
    }

    /// `s + page_size` overflowed here: debug panicked on the add, release
    /// wrapped to `e < s` and the caller's `&v[s..e]` panicked instead. The
    /// doc comment promises a clamp, not a panic, so it must hold for every
    /// `usize` — not just the ones a real `Vec` length can produce.
    #[test]
    fn page_bounds_stays_ordered_at_the_top_of_the_range() {
        let n = usize::MAX;
        let (s, e) = page_bounds(n, n / 2 + 1, 1);
        assert!(s <= e, "bounds must stay ordered, got {s}..{e}");
        assert!(e <= n, "the end must stay clamped to n, got {e}");
    }
}

pub(crate) struct SearchUi {
    pub(crate) query: String,
    pub(crate) cat: String,
    pub(crate) s_col: SortCol,
    pub(crate) s_dir: SortDir,
    pub(crate) results: Arc<Mutex<Arc<Vec<TorrentResult>>>>,
    pub(crate) state: Arc<Mutex<SearchState>>,
    pub(crate) count: Arc<Mutex<usize>>,
    /// Monotonic search counter; bumped per search so stale threads can
    /// detect they were superseded and discard their response.
    pub(crate) epoch: Arc<AtomicU64>,
    /// Indexers answered / asked in the current fan-out. Drives the
    /// "3/9 indexers" part of the status line: the rows can all be on screen
    /// while one slow tracker still holds the search open.
    pub(crate) answered: Arc<AtomicUsize>,
    pub(crate) targets: Arc<AtomicUsize>,
    /// Indexers that answered with an error in the current fan-out, by id. Shown
    /// in the status line: a tracker that cannot be reached used to vanish into
    /// the answered/targets count and look like "no results".
    /// (id, short reason) per failed source — the reason is what makes the note
    /// actionable ("therarbg (TooManyRequests)" rather than just a name).
    pub(crate) failed: Arc<std::sync::Mutex<Vec<(String, String)>>>,
    /// Rows each source returned in the current search, for the status line.
    pub(crate) per_source: crate::jackett::PerSource,
    /// Sources that crossed the connection-failure threshold; the UI thread owns
    /// the config, so it does the disabling and then empties this.
    pub(crate) to_disable: Arc<Mutex<Vec<String>>>,
    /// Names switched off automatically, shown until the next search.
    pub(crate) auto_disabled: Vec<String>,
    pub(crate) last_query: String,
    pub(crate) page: usize,
}

impl Default for SearchUi {
    fn default() -> Self {
        Self {
            query: String::new(),
            cat: "All".into(),
            s_col: SortCol::Seeds,
            s_dir: SortDir::Desc,
            // Arc-shared so per-frame reads are refcount bumps, not deep copies.
            results: Arc::new(Mutex::new(Arc::new(vec![]))),
            state: Arc::new(Mutex::new(SearchState::Idle)),
            count: Arc::new(Mutex::new(0)),
            epoch: Arc::new(AtomicU64::new(0)),
            answered: Arc::new(AtomicUsize::new(0)),
            targets: Arc::new(AtomicUsize::new(0)),
            failed: Arc::new(std::sync::Mutex::new(Vec::new())),
            per_source: Arc::new(Mutex::new(Vec::new())),
            to_disable: Arc::new(Mutex::new(Vec::new())),
            auto_disabled: Vec::new(),
            last_query: String::new(),
            page: 0,
        }
    }
}

/// Indexer list + app-update check (background network state).
pub(crate) struct NetState {
    pub(crate) indexers: Vec<String>,
    /// Every indexer Jackett knows (configured or not) — the "add from
    /// catalogue" list in the indexer popup.
    pub(crate) catalogue: Vec<String>,
    /// Filter text for that list.
    pub(crate) cat_query: String,
    /// Is the indexer window (enable/disable + catalogue) open?
    pub(crate) idx_open: bool,
    /// Selected catalogue group (index into `jackett::CATALOGUE_GROUPS`), if any.
    pub(crate) cat_group: Option<usize>,
    pub(crate) indexer: String,
    pub(crate) indexers_loading: bool,
    pub(crate) indexers_handle: std::sync::mpsc::Sender<Option<crate::jackett::IndexerCatalogue>>,
    pub(crate) indexers_rx: std::sync::mpsc::Receiver<Option<crate::jackett::IndexerCatalogue>>,
    /// (jackett_url, api_key) of the last indexer fetch attempt — lets the UI
    /// loop re-fetch automatically when settings change instead of only once.
    pub(crate) indexers_fetched_for: Option<(String, String)>,
    /// Earliest time to retry after a failed fetch (Jackett may still be
    /// booting); None = retry allowed immediately.
    pub(crate) indexers_retry_at: Option<Instant>,
    /// When the in-flight indexer fetch started, so a worker that died without
    /// reporting can be reaped instead of leaving `indexers_loading` set.
    pub(crate) indexers_started: Option<Instant>,
    pub(crate) update_checked: bool,
    pub(crate) update_tx: std::sync::mpsc::Sender<Option<String>>,
    pub(crate) update_rx: std::sync::mpsc::Receiver<Option<String>>,
    /// Result of the last "send to qBittorrent" attempt: `Ok`/`Err` message,
    /// handed back from the worker thread so the toast renders on the UI thread.
    pub(crate) qbt_tx: std::sync::mpsc::Sender<Result<(), String>>,
    pub(crate) qbt_rx: std::sync::mpsc::Receiver<Result<(), String>>,
    pub(crate) jackett_ok: Option<bool>,
}

impl Default for NetState {
    fn default() -> Self {
        let (indexers_handle, indexers_rx) =
            std::sync::mpsc::channel::<Option<crate::jackett::IndexerCatalogue>>();
        let (update_tx, update_rx) = std::sync::mpsc::channel::<Option<String>>();
        let (qbt_tx, qbt_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        Self {
            indexers: crate::sources::native_ids(),
            catalogue: vec![],
            cat_query: String::new(),
            idx_open: false,
            cat_group: None,
            indexer: "All".into(),
            indexers_loading: false,
            indexers_handle,
            indexers_rx,
            indexers_fetched_for: None,
            indexers_retry_at: None,
            indexers_started: None,
            update_checked: false,
            update_tx,
            update_rx,
            qbt_tx,
            qbt_rx,
            jackett_ok: None,
        }
    }
}

/// UI chrome state: tabs, panels, selection, batch mode, toasts, spinner.
/// Which rows a CSV export writes: the ticked ones when anything is ticked, else
/// the whole filtered view (the old behaviour). Ticks are indices into the same
/// sorted view the export is handed, so an index past the end is simply skipped.
pub(crate) fn csv_picks<'a>(
    rows: &'a [TorrentResult],
    ticks: &std::collections::HashSet<usize>,
) -> Vec<&'a TorrentResult> {
    if ticks.is_empty() {
        return rows.iter().collect();
    }
    rows.iter()
        .enumerate()
        .filter(|(i, _)| ticks.contains(i))
        .map(|(_, r)| r)
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SettingsPage {
    Connections,
    Display,
    Columns,
    Cardigann,
}

pub(crate) struct UiState {
    pub(crate) tab: crate::jackett::Tab,
    pub(crate) show_settings: bool,
    pub(crate) settings_page: SettingsPage,
    /// (theme, accent, font_size bits) last pushed into egui's style. Pushing
    /// the same visuals + widget theme every frame was re-registering the style
    /// providers every repaint; skip when nothing that feeds them changed.
    pub(crate) theme_applied: Option<(crate::themes::Theme, Option<[u8; 3]>, u32)>,
    /// `finalize_results` (dedupe) ran for the settled search. Cleared when a
    /// search starts/clears so the O(n) pass happens once, not every frame.
    pub(crate) search_finalized: bool,
    /// Filters panel on a phone: `None` = auto (open on a desktop, folded away
    /// at phone width so the results table keeps the screen), `Some` = the
    /// user's own choice, kept while the window stays narrow.
    pub(crate) filters_open: Option<bool>,
    pub(crate) key_vis: bool,
    pub(crate) selected: Option<usize>,
    pub(crate) detail_open: bool,
    pub(crate) detail_width: f32,
    pub(crate) show_hist: bool,
    /// Screen rect of the recent-searches dropdown from the last frame. The
    /// field asks it before hiding the popup on focus loss: a click ON the popup
    /// is itself a focus loss, and hiding it in that same frame swallowed the
    /// click (nothing happened when a past search was picked).
    pub(crate) hist_rect: Option<egui::Rect>,
    /// Right-click → "Select all" was picked: the Ctrl+A is queued and replayed
    /// before the query field draws on the next frame.
    pub(crate) select_all_next: bool,
    /// Column widths for the results table, in the order the columns are shown.
    /// The table is built from these (`Column::exact`), so a drag changes exactly
    /// one column and the view scrolls horizontally instead of squeezing a
    /// neighbour — egui_extras' own widths live in a private TableState that
    /// cannot be read back to size a wrapping ScrollArea.
    pub(crate) col_w: Vec<f32>,
    /// Signature of the visible column set; when it changes the widths reset.
    pub(crate) col_w_sig: Option<u64>,
    /// (column index, pointer x at drag start, width at drag start)
    pub(crate) col_drag: Option<(usize, f32, f32)>,
    pub(crate) toasts: Vec<Toast>,
    pub(crate) hovered: Option<usize>,
    pub(crate) fav_search: String,
    pub(crate) sel_mode: bool,
    pub(crate) sel_set: std::collections::HashSet<usize>,
    pub(crate) show_color_picker: bool,
    pub(crate) t_start: Option<Instant>,
    pub(crate) t_done: Option<f64>,
    pub(crate) notified: bool,
    /// Edit buffers for the Settings numeric fields. They cannot be rebuilt from
    /// the (clamped) config every frame: each keystroke was clamped and fed back
    /// into the widget, so typing "10" landed on 50 and "100" on 120.
    pub(crate) timeout_buf: String,
    pub(crate) rss_secs_buf: String,
    /// Settings → Cardigann: catalog loaded once (lazy), the filter box text
    /// and the selected definition id.
    pub(crate) cardigann_defs: Option<Result<Vec<crate::cardigann::DefInfo>, String>>,
    pub(crate) cardigann_filter: String,
    pub(crate) cardigann_sel: Option<String>,
    /// Settings → Cardigann custom-YAML editor: id, YAML text, last result
    /// message (text, ok?).
    pub(crate) cg_custom_id: String,
    pub(crate) cg_custom_yaml: String,
    pub(crate) cg_custom_msg: Option<(String, bool)>,
    /// Signature of everything that decides which torrent sits at which row.
    /// When it changes, row-indexed selection state is dropped (see
    /// `view_signature` / `clear_row_selection`).
    pub(crate) view_sig: Option<u64>,
    /// Animation progress for search state transitions
    pub(crate) search_state_anim: f32,
    /// Previous search state for transition animation
    pub(crate) prev_search_state: SearchState,
    /// Animation progress for table content changes (page/filter/sort)
    pub(crate) table_anim: f32,
    /// Last drawn page — bump table_anim when it changes
    pub(crate) last_table_page: usize,
    /// Animation progress for the detail panel open/close (0=hidden, 1=open)
    pub(crate) detail_anim: f32,
    /// Previous detail_open value — drive detail_anim on change
    pub(crate) prev_detail_open: bool,
    /// Cached detail row — survives `selected` being cleared on close so the
    /// fade-out animation has content to render.
    pub(crate) detail_row: Option<TorrentResult>,
    /// Last window-size config write (throttles resize persistence).
    pub(crate) win_save_at: Option<Instant>,
    /// Last filter keystroke; Some = config write pending until it is 400 ms old.
    pub(crate) filter_change_at: Option<Instant>,
    /// File list for the result whose picker is open (multi-file torrents).
    pub(crate) pick: Option<PickFiles>,
    pub(crate) pick_tx: std::sync::mpsc::Sender<Result<Vec<crate::player::FileEntry>, String>>,
    pub(crate) pick_rx: std::sync::mpsc::Receiver<Result<Vec<crate::player::FileEntry>, String>>,
}

/// File list for one result, so a season pack can play the episode you picked.
/// What the picker shows after the user gave up on a listing (Cancel or Escape).
pub(crate) const PICK_CANCELLED: &str = "Cancelled — Retry to list files";

/// Toast when a listing is abandoned before it finished.
pub(crate) const PICK_STOPPED: &str = "Stopped listing files";

/// Shown on a feed whose worker died without reporting. The watchdog in
/// `poll_rss` fails the feed so the normal backoff retries it.
pub(crate) const RSS_WATCHDOG_MSG: &str = "The feed fetch stopped responding";

#[derive(Clone, Default)]
pub(crate) struct PickFiles {
    /// Result title the list belongs to.
    pub(crate) key: String,
    pub(crate) files: Vec<crate::player::FileEntry>,
    /// Chosen file; `None` keeps webtorrent's default (the largest file).
    pub(crate) sel: Option<usize>,
    pub(crate) loading: bool,
    pub(crate) err: Option<String>,
    /// Case-insensitive filter for long season packs.
    pub(crate) filter: String,
    /// Whether the chooser window is open (the list outlives it).
    pub(crate) window: bool,
    /// The magnet this listing belongs to, so a newer pick can abandon it.
    pub(crate) magnet: String,
    /// The user pressed Cancel: the late "no metadata" answer must not overwrite
    /// the cancelled state.
    pub(crate) cancelled: bool,
    /// When the listing started — the loading label counts up from here so a
    /// slow swarm reads as "6 s" and not as a hang. (`Option` only because
    /// `Instant` has no `Default`, and a manual `Default` for this struct drifts.)
    pub(crate) started: Option<std::time::Instant>,
}

impl Default for UiState {
    fn default() -> Self {
        let (pick_tx, pick_rx) = std::sync::mpsc::channel();
        Self {
            tab: crate::jackett::Tab::Search,
            show_settings: false,
            settings_page: SettingsPage::Connections,
            cardigann_defs: None,
            cardigann_filter: String::new(),
            cardigann_sel: None,
            cg_custom_id: String::new(),
            cg_custom_yaml: String::new(),
            cg_custom_msg: None,
            theme_applied: None,
            search_finalized: false,
            filters_open: None,
            key_vis: false,
            selected: None,
            detail_open: false,
            detail_width: 295.0,
            show_hist: false,
            hist_rect: None,
            select_all_next: false,
            col_w: Vec::new(),
            col_w_sig: None,
            col_drag: None,
            toasts: vec![],
            hovered: None,
            fav_search: String::new(),
            sel_mode: false,
            sel_set: std::collections::HashSet::new(),
            show_color_picker: false,
            t_start: None,
            t_done: None,
            notified: false,
            search_state_anim: 1.0, // Start fully visible
            prev_search_state: SearchState::Idle,
            table_anim: 1.0, // Start fully visible
            last_table_page: 0,
            detail_anim: 0.0, // Detail panel starts hidden
            prev_detail_open: false,
            detail_row: None,
            view_sig: None,
            timeout_buf: String::new(),
            rss_secs_buf: String::new(),
            // Grace period: don't persist size until 3s after launch, so the
            // pre-restore default never clobbers the saved window size.
            win_save_at: Some(Instant::now()),
            filter_change_at: None,
            pick: None,
            pick_tx,
            pick_rx,
        }
    }
}

/// RSS feed list + detail + add/edit form state.
pub(crate) struct RssUi {
    pub(crate) rss_feeds: Vec<crate::rss::RssFeedState>,
    pub(crate) rss_last_refresh: Vec<Instant>,
    pub(crate) rss_next_token: u64,
    pub(crate) rss_tx: std::sync::mpsc::Sender<(u64, Result<Vec<RssItem>, String>)>,
    pub(crate) rss_rx: std::sync::mpsc::Receiver<(u64, Result<Vec<RssItem>, String>)>,
    pub(crate) rss_selected: usize,
    pub(crate) rss_detail: Option<usize>,
    pub(crate) rss_filter: String,
    pub(crate) rss_add_mode: bool,
    pub(crate) rss_edit_idx: Option<usize>,
    pub(crate) rss_new_cfg: RssFeedConfig,
}

impl RssUi {
    pub(crate) fn new(feeds: &[RssFeedConfig]) -> Self {
        let (rss_tx, rss_rx) = std::sync::mpsc::channel();
        let n = feeds.len();
        Self {
            rss_feeds: feeds
                .iter()
                .map(|c| crate::rss::RssFeedState::new(c.clone()))
                .collect(),
            rss_last_refresh: vec![Instant::now(); n],
            rss_next_token: 1,
            rss_tx,
            rss_rx,
            rss_selected: 0,
            rss_detail: None,
            rss_filter: String::new(),
            rss_add_mode: false,
            rss_edit_idx: None,
            rss_new_cfg: crate::rss::RssFeedConfig::new_default(),
        }
    }

    /// Remove one feed and keep every index-based UI timestamp aligned:
    /// refresh timestamp, selected feed, and the edit form's feed index.
    pub(crate) fn remove_feed(&mut self, idx: usize) -> Option<crate::rss::RssFeedState> {
        if idx >= self.rss_feeds.len() {
            return None;
        }
        let feed = self.rss_feeds.remove(idx);
        if idx < self.rss_last_refresh.len() {
            self.rss_last_refresh.remove(idx);
        }
        self.rss_detail = None;
        self.rss_edit_idx = match self.rss_edit_idx {
            Some(e) if e == idx => None,
            Some(e) if e > idx => Some(e - 1),
            other => other,
        };
        if self.rss_selected > idx {
            self.rss_selected -= 1;
        }
        if self.rss_selected >= self.rss_feeds.len() && !self.rss_feeds.is_empty() {
            self.rss_selected = self.rss_feeds.len() - 1;
        }
        Some(feed)
    }

    /// Apply a completed fetch by its token. Matching by token means a
    /// deleted feed's late result is dropped, while a surviving feed that
    /// shifted index after the delete still receives its own result.
    pub(crate) fn apply_fetch_result(&mut self, token: u64, result: Result<Vec<RssItem>, String>) {
        if let Some(feed) = self.rss_feeds.iter_mut().find(|f| f.fetch_token == token) {
            feed.apply_result(result);
        }
    }
}

/// Row action requested from the Downloads tab.
#[derive(Clone, Copy)]
pub(crate) enum DownloadAct {
    Pause,
    Resume,
    Remove { delete_files: bool },
}

/// Messages back from the Downloads tab workers.
pub(crate) enum DownloadMsg {
    List(Result<Vec<crate::qbittorrent::QbtTorrent>, String>),
    Action {
        hash: String,
        act: DownloadAct,
        res: Result<(), String>,
    },
}

/// A torrent awaiting Remove confirmation in the Downloads tab.
pub(crate) struct PendingRemove {
    pub(crate) hash: String,
    pub(crate) name: String,
    /// True when the torrent has any downloaded data (checkbox is hidden otherwise).
    pub(crate) has_files: bool,
    /// User opted to delete the downloaded data along with the torrent.
    pub(crate) delete_files: bool,
}

/// Sortable Downloads table columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum DlSort {
    Name,
    Size,
    Progress,
    State,
    Dl,
    Up,
    Eta,
}

/// Downloads tab: qBittorrent's live torrent list and its refresh worker.
pub(crate) struct DownloadsUi {
    pub(crate) rows: Vec<crate::qbittorrent::QbtTorrent>,
    pub(crate) loading: bool,
    pub(crate) error: Option<String>,
    /// Last fetch start (success or failure): throttles auto-refresh.
    pub(crate) last_fetch: Option<Instant>,
    /// Worker start time; a dead worker is reaped after `fetch_expired`.
    pub(crate) started: Option<Instant>,
    /// Hashes with a pause/resume request in flight (button disabled).
    pub(crate) acting: std::collections::HashSet<String>,
    /// Remove confirmation dialog state; `Some` while the dialog is open.
    pub(crate) pending_remove: Option<PendingRemove>,
    pub(crate) tx: std::sync::mpsc::Sender<DownloadMsg>,
    pub(crate) rx: std::sync::mpsc::Receiver<DownloadMsg>,
}

impl Default for DownloadsUi {
    fn default() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Self {
            rows: Vec::new(),
            loading: false,
            error: None,
            last_fetch: None,
            started: None,
            acting: std::collections::HashSet::new(),
            pending_remove: None,
            tx,
            rx,
        }
    }
}

/// Background state for saved searches. Deliberately smaller than `RssUi`:
/// polls only, no lists or detail state until the Watches tab lands; the
/// watch models live in `Config::watches`.
pub(crate) struct WatchUi {
    pub(crate) last_refresh: Vec<Instant>,
    pub(crate) in_flight: Vec<bool>,
    pub(crate) failures: Vec<u32>,
    /// Per-watch display state for the Watches tab: Idle/Loading/Ok/Error,
    /// last error message, and unseen new rows from the most recent poll.
    pub(crate) status: Vec<FeedStatus>,
    pub(crate) errors: Vec<Option<String>>,
    pub(crate) last_new: Vec<usize>,
    pub(crate) tx:
        std::sync::mpsc::Sender<(u64, Result<Vec<crate::jackett::TorrentResult>, String>)>,
    pub(crate) rx:
        std::sync::mpsc::Receiver<(u64, Result<Vec<crate::jackett::TorrentResult>, String>)>,
}

impl WatchUi {
    pub(crate) fn new(n: usize) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Self {
            last_refresh: vec![Instant::now(); n],
            in_flight: vec![false; n],
            failures: vec![0; n],
            status: vec![FeedStatus::Idle; n],
            errors: vec![None; n],
            last_new: vec![0; n],
            tx,
            rx,
        }
    }

    /// Keep the per-watch vectors aligned with Config::watches after an add.
    /// New watches start due immediately; removed ones go through `remove`.
    pub(crate) fn sync(&mut self, n: usize) {
        self.last_refresh.resize(n, Instant::now());
        self.in_flight.resize(n, false);
        self.failures.resize(n, 0);
        self.status.resize(n, FeedStatus::Idle);
        self.errors.resize(n, None);
        self.last_new.resize(n, 0);
    }

    /// Drop one watch's slot. Removing the last slot with `resize` instead
    /// shifted every later watch's status/failure/new count onto its neighbour.
    /// An in-flight result for the deleted id is ignored in `poll_watches`.
    pub(crate) fn remove(&mut self, idx: usize) {
        if idx < self.last_refresh.len() {
            self.last_refresh.remove(idx);
            self.in_flight.remove(idx);
            self.failures.remove(idx);
            self.status.remove(idx);
            self.errors.remove(idx);
            self.last_new.remove(idx);
        }
    }
}

/// Settings connection-check state. One check at a time (the buttons disable
/// while one is in flight); each server row keeps its own last result.
pub(crate) struct ConnUi {
    pub(crate) tx: std::sync::mpsc::Sender<(crate::conncheck::Service, Result<String, String>)>,
    pub(crate) rx: std::sync::mpsc::Receiver<(crate::conncheck::Service, Result<String, String>)>,
    pub(crate) in_flight: Option<crate::conncheck::Service>,
    pub(crate) in_flight_sig: Option<u64>,
    pub(crate) results:
        std::collections::BTreeMap<crate::conncheck::Service, (u64, Result<String, String>)>,
}

impl ConnUi {
    pub(crate) fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Self {
            tx,
            rx,
            in_flight: None,
            in_flight_sig: None,
            results: std::collections::BTreeMap::new(),
        }
    }

    pub(crate) fn start(&mut self, svc: crate::conncheck::Service, cfg: Config) -> bool {
        if self.in_flight.is_some() {
            return false;
        }
        self.in_flight = Some(svc);
        self.in_flight_sig = Some(svc.signature(&cfg));
        crate::conncheck::start(svc, cfg, self.tx.clone());
        true
    }

    pub(crate) fn poll(&mut self) {
        while let Ok((svc, res)) = self.rx.try_recv() {
            self.in_flight = None;
            let sig = self.in_flight_sig.take().unwrap_or(0);
            self.results.insert(svc, (sig, res));
        }
    }
}

impl Default for App {
    fn default() -> Self {
        // A crash or a kill leaves last session's streamed pieces on disk; they
        // are never reused (webtorrent re-verifies them, which then stalls Play).
        crate::player::prune_stream_cache();
        let cfg = crate::config::load_cfg();
        // A source that was one failure from being switched off still is.
        crate::jackett::seed_source_fails(&cfg.source_fails);
        let pal = Pal::from(&cfg.theme, cfg.accent);
        let tokens = VisualTokens::default();
        let rss = RssUi::new(&cfg.rss_feeds);
        let watch = WatchUi::new(cfg.watches.len());
        let conn = ConnUi::new();
        // Restore the last active tab (persisted across sessions).
        let tab = cfg
            .last_tab
            .as_deref()
            .and_then(Tab::from_key)
            .unwrap_or(Tab::Search);
        let ui = UiState {
            tab,
            ..UiState::default()
        };
        // Prefill the box with last session's query; the search itself is the
        // user's call (window size and tab already restore without running code).
        let mut seed_query = None;
        if !cfg.last_query.trim().is_empty() {
            seed_query = Some(cfg.last_query.clone());
        }
        let mut app = Self {
            cfg,
            pal,
            tokens,
            base_ppp: 0.0,
            search: SearchUi {
                query: seed_query.unwrap_or_default(),
                ..SearchUi::default()
            },
            view_cache: ViewCache::default(),
            net: NetState::default(),
            ui,
            rss,
            watch,
            conn,
            downloads: DownloadsUi::default(),
        };
        // Report an unreadable config in the UI: stderr is invisible in a GUI
        // launch and the user needs to know their settings were reset (and that a
        // backup was kept).
        if let Some(w) = crate::config::CONFIG_LOAD_WARNING.get() {
            let (msg, col) = (w.clone(), app.pal.yellow);
            app.toast(&msg, col);
        }
        // SIGTERM should flush pending state + close cleanly, not vanish.
        crate::term::install_and_watch();
        app
    }
}

impl App {
    /// Write the config if a debounced filter edit is still pending.
    pub(crate) fn flush_pending_filter(&mut self) {
        if self.ui.filter_change_at.take().is_some() {
            let _ = save_cfg(&self.cfg);
        }
    }

    /// Re-fetch Jackett's configured indexers. Jackett has no API for adding one
    /// (`/api/v2.0/indexers/*` is UI-session gated — a DELETE or POST there
    /// redirects to /UI/Login even with a valid API key), so the app links to
    /// Jackett's own dashboard and then reloads the list from here.
    pub(crate) fn refresh_indexers(&mut self) {
        let (url, key) = {
            let (u, k) = self.cfg.server_creds();
            (u.to_string(), k.to_string())
        };
        if self.net.indexers_loading || key.is_empty() {
            return;
        }
        let prowlarr = self.cfg.prowlarr_active();
        let handle = self.net.indexers_handle.clone();
        self.net.indexers_fetched_for = Some((url.clone(), key.clone()));
        self.net.indexers_loading = true;
        self.net.indexers_started = Some(Instant::now());
        std::thread::spawn(move || {
            let list = if prowlarr {
                crate::prowlarr::fetch_indexers(&url, &key)
            } else {
                crate::jackett::fetch_indexers(&url, &key)
            };
            let _ = handle.send(list);
            crate::wake_ui();
        });
    }

    /// Fail an indexer fetch whose worker died without reporting.
    ///
    /// `indexers_loading` is set before the worker spawns and cleared only when
    /// a result arrives, so a panicking worker would block both the automatic
    /// retry and [`App::refresh_indexers`] for the life of the process. Failing
    /// it the same way an unreachable Jackett is failed turns that into a
    /// normal retry instead of a stuck flag.
    pub(crate) fn reap_indexers(net: &mut NetState) {
        if !net.indexers_loading || !crate::fetch_expired(net.indexers_started) {
            return;
        }
        net.jackett_ok = Some(false);
        net.indexers_retry_at = Some(Instant::now() + Duration::from_secs(60));
        net.indexers_loading = false;
        net.indexers_started = None;
    }

    /// Switch tabs, persisting the choice so the next launch reopens here.
    pub(crate) fn set_tab(&mut self, tab: Tab) {
        self.cfg.last_tab = Some(tab.key().to_string());
        self.ui.tab = tab;
        let _ = save_cfg(&self.cfg);
    }

    /// Dismiss the detail pane. A listing still running for the row it showed has
    /// no reader left, so it is abandoned exactly as the picker's Cancel does.
    /// Returns whether a running listing was abandoned, so the caller can say so.
    pub(crate) fn close_detail(&mut self) -> bool {
        let mut abandoned = false;
        if let Some(p) = self.ui.pick.as_mut()
            && p.loading
        {
            abandoned = true;
            crate::player::abandon(&p.magnet);
            p.loading = false;
            p.cancelled = true;
            p.err = Some(PICK_CANCELLED.to_string());
        }
        self.ui.detail_open = false;
        self.ui.selected = None;
        // Say it here rather than at each caller: Escape, the ✕, Cancel, a row switch,
        // a view change and a new search all reach this, and a spinner vanishing with
        // no word reads as a bug.
        if abandoned {
            self.toast(PICK_STOPPED, self.pal.sub);
        }
        // Esc is handled after the frame was drawn: without this the pane stays on
        // screen until the next event (the app parks while idle).
        crate::wake_ui();
        abandoned
    }

    /// Empty the search box and put the results back to the welcome screen.
    ///
    /// Clearing only the text left the table and the status line still describing
    /// the previous query ("12 results for \"iso\"") under an empty field, and an
    /// in-flight fan-out could land its rows afterwards. The epoch bump is what
    /// stops that: a worker whose epoch is stale drops its batch.
    pub(crate) fn clear_search(&mut self) {
        self.search.query.clear();
        self.ui.show_hist = false;
        self.ui.hist_rect = None;
        self.close_detail();
        self.ui.detail_row = None;
        self.ui.sel_set.clear();
        self.ui.sel_mode = false;
        self.ui.hovered = None;
        self.search.last_query.clear();
        self.search.page = 0;
        self.ui.t_start = None;
        self.ui.t_done = None;
        self.ui.search_finalized = false;
        self.search.epoch.fetch_add(1, Ordering::Relaxed);
        *lock_or_recover(&self.search.results) = Arc::new(vec![]);
        *lock_or_recover(&self.search.count) = 0;
        *lock_or_recover(&self.search.state) = SearchState::Idle;
    }

    pub(crate) fn do_search(&mut self) {
        let q = self.search.query.trim().to_string();
        if q.is_empty() {
            return;
        }
        if self.cfg.api_key.trim().is_empty() {
            set_err(
                &self.search.state,
                "No API key — open Settings and paste your Jackett API key.".into(),
            );
            self.set_settings_open(true);
            return;
        }
        self.cfg.history.retain(|h| h != &q);
        self.cfg.history.insert(0, q.clone());
        self.cfg.history.truncate(20);
        self.cfg.last_query = q.clone();
        let _ = save_cfg(&self.cfg);
        self.close_detail();
        self.ui.detail_row = None; // drop cached detail from previous search
        self.ui.show_hist = false;
        self.search.page = 0;
        self.ui.sel_set.clear();
        self.ui.sel_mode = false;
        self.search.last_query = q.clone();
        self.ui.hovered = None;
        self.ui.t_start = Some(Instant::now());
        self.ui.t_done = None;
        self.ui.notified = false;
        self.ui.search_finalized = false;
        *lock_or_recover(&self.search.results) = Arc::new(vec![]);
        *lock_or_recover(&self.search.count) = 0;
        let generation = self.search.epoch.fetch_add(1, Ordering::Relaxed) + 1;
        self.search.answered.store(0, Ordering::Relaxed);
        // Fan out per indexer so results land as each tracker answers.
        let targets = crate::jackett::search_targets(
            &self.net.indexer,
            &self.net.indexers,
            &self.cfg.disabled_indexers,
        );
        self.search.targets.store(targets.len(), Ordering::Relaxed);
        lock_or_recover(&self.search.failed).clear();
        lock_or_recover(&self.search.per_source).clear();
        lock_or_recover(&self.search.to_disable).clear();
        self.search.auto_disabled.clear();
        start_search(
            self.cfg.jackett_url.clone(),
            self.cfg.api_key.clone(),
            self.cfg
                .prowlarr_active()
                .then(|| (self.cfg.prowlarr_url.clone(), self.cfg.prowlarr_key.clone())),
            q,
            self.search.cat.clone(),
            targets,
            self.cfg.timeout_secs,
            Arc::clone(&self.search.results),
            Arc::clone(&self.search.state),
            Arc::clone(&self.search.count),
            Arc::clone(&self.search.epoch),
            Arc::clone(&self.search.answered),
            Arc::clone(&self.search.failed),
            Arc::clone(&self.search.per_source),
            Arc::clone(&self.search.to_disable),
            self.cfg.dedupe,
            generation,
        );
    }

    /// Switch off sources that keep failing to connect, once each, and remember
    /// the names so the status line can say who was dropped.
    pub(crate) fn apply_auto_disables(&mut self) {
        let due = std::mem::take(&mut *lock_or_recover(&self.search.to_disable));
        let mut changed = false;
        for id in due {
            if !self.cfg.disabled_indexers.contains(&id) {
                self.cfg.disabled_indexers.push(id.clone());
                self.search.auto_disabled.push(id);
                changed = true;
            }
        }
        // Streaks move as every source answers, so writing them mid-fan-out would
        // mean a config write per search. Persist once the fan-out is over — and
        // immediately when a source was just switched off.
        let searching = matches!(
            *lock_or_recover(&self.search.state),
            crate::jackett::SearchState::Searching
        );
        if changed || !searching {
            let live = crate::jackett::source_fails_snapshot();
            if live != self.cfg.source_fails {
                self.cfg.source_fails = live;
                changed = true;
            }
        }
        if changed {
            let _ = crate::config::save_cfg(&self.cfg);
        }
    }

    /// Copy all magnet links from the batch-selected rows (one per line).
    /// Takes the frame's shared `ResultsView` instead of recomputing it.
    pub(crate) fn copy_selected_magnets(&mut self, ui: &egui::Ui, sorted: &[TorrentResult]) {
        let magnets: Vec<&str> = self
            .ui
            .sel_set
            .iter()
            .filter_map(|&i| sorted.get(i))
            .filter_map(|r| r.magnet_uri.as_deref())
            .filter(|m| is_magnet(m))
            .collect();
        if magnets.is_empty() {
            self.toast("No valid magnets selected", self.pal.yellow);
            return;
        }
        let text = magnets.join("\n");
        ui.ctx().copy_text(text);
        self.toast(
            &format!(
                "Copied {} magnet{}",
                magnets.len(),
                if magnets.len() == 1 { "" } else { "s" }
            ),
            self.pal.green,
        );
        self.ui.sel_mode = false;
        self.ui.sel_set.clear();
    }

    /// Whether a torrent with this title is already saved. The results table
    /// shows a filled star and a "Remove" tooltip when it is.
    pub(crate) fn is_fav(&self, title: &str) -> bool {
        self.cfg.favorites.iter().any(|f| f.title == title)
    }

    pub(crate) fn add_fav(&mut self, r: &TorrentResult) {
        if self.is_fav(&r.title) {
            self.toast("Already in Favorites", self.pal.yellow);
            return;
        }
        self.cfg.favorites.push(Favorite {
            title: r.title.clone(),
            magnet: r.magnet_uri.clone(),
            link: r.link.clone(),
            tracker: r.tracker.clone(),
            size: r.size,
            seeders: r.seeders,
            saved_at: now_str(),
        });
        let _ = save_cfg(&self.cfg);
        self.toast("Saved to Favorites", self.pal.yellow);
    }

    pub(crate) fn toast(&mut self, msg: &str, col: Color32) {
        self.ui.toasts.retain(|t| t.msg != msg);
        self.ui.toasts.push(Toast {
            msg: msg.into(),
            ttl: 2.5,
            col,
            anim_progress: 0.0,
        });
    }

    /// Fire a desktop notification when a search completes while the window
    /// is hidden (minimized to tray). No-op on failure / missing daemon.
    #[cfg(target_os = "android")]
    pub(crate) fn notify_search_done(&mut self) {}

    #[cfg(not(target_os = "android"))]
    pub(crate) fn notify_search_done(&mut self) {
        let n = *lock_or_recover(&self.search.count);
        let q = self.search.last_query.clone();
        if let Ok(h) = notify_rust::Notification::new()
            .summary("TorrentX — search complete")
            .body(&format!(
                "{n} {} for \u{201c}{q}\u{201d}",
                if n == 1 { "result" } else { "results" }
            ))
            .appname("TorrentX")
            .timeout(notify_rust::Timeout::Milliseconds(5000))
            .show()
        {
            let _ = h;
        }
    }

    /// Desktop notification for a watch finding new matches. Same Android
    /// split as `notify_search_done`; failures (no daemon) are ignored.
    #[cfg(target_os = "android")]
    pub(crate) fn notify_watch(&self, _summary: &str, _body: &str) {}

    #[cfg(not(target_os = "android"))]
    pub(crate) fn notify_watch(&self, summary: &str, body: &str) {
        if let Ok(h) = notify_rust::Notification::new()
            .summary(summary)
            .body(body)
            .appname("TorrentX")
            .timeout(notify_rust::Timeout::Milliseconds(6000))
            .show()
        {
            let _ = h;
        }
    }

    pub(crate) fn set_theme(&mut self, t: Theme) {
        self.cfg.theme = t;
        self.pal = Pal::from(&self.cfg.theme, self.cfg.accent);
        let _ = save_cfg(&self.cfg);
    }

    /// Send a magnet link to the configured qBittorrent instance on a worker
    /// thread; the result arrives on `net.qbt_rx` as a toast.
    pub(crate) fn send_magnet_to_qbt(&mut self, magnet: &str) {
        let Some(q) = crate::qbittorrent::Qbt::from_cfg(&self.cfg) else {
            self.toast(&crate::qbittorrent::not_configured_hint(), self.pal.sub);
            return;
        };
        let m = magnet.to_string();
        self.toast("Sending to qBittorrent…", self.pal.accent);
        let tx = self.net.qbt_tx.clone();
        std::thread::spawn(move || {
            let res = q.add_magnet(&m);
            let _ = tx.send(res);
            crate::wake_ui();
        });
    }

    // ── RSS helpers ───────────────────────────────────────────────────────

    pub(crate) fn sync_rss_configs(&mut self) {
        self.cfg.rss_feeds = self
            .rss
            .rss_feeds
            .iter()
            .map(|f| f.config.clone())
            .collect();
        let _ = save_cfg(&self.cfg);
    }

    pub(crate) fn refresh_feed(&mut self, idx: usize) {
        if idx >= self.rss.rss_feeds.len() {
            return;
        }
        if self.rss.rss_feeds[idx].status == FeedStatus::Loading {
            return;
        } // already in flight
        self.rss.rss_feeds[idx].status = FeedStatus::Loading;
        self.rss.rss_feeds[idx].error = None;
        if self.rss.rss_last_refresh.len() == self.rss.rss_feeds.len() {
            self.rss.rss_last_refresh[idx] = Instant::now();
        }
        let token = self.rss.rss_next_token;
        self.rss.rss_next_token = token.saturating_add(1).max(1);
        self.rss.rss_feeds[idx].fetch_token = token;
        let tx = self.rss.rss_tx.clone();
        let prowlarr = self.cfg.prowlarr_active();
        let (base, key) = {
            let (url, key) = self.cfg.server_creds();
            (url.to_string(), key.to_string())
        };
        let cfg = self.rss.rss_feeds[idx].config.clone();
        let to = self.cfg.timeout_secs;
        start_rss_fetch(base, key, cfg, to, token, tx, prowlarr);
    }

    pub(crate) fn refresh_all_feeds(&mut self) {
        for i in 0..self.rss.rss_feeds.len() {
            if self.rss.rss_feeds[i].config.enabled {
                self.refresh_feed(i);
            }
        }
    }

    // ── Saved searches (watches) ──────────────────────────────────────────

    /// Save the current query + category + filter snapshot as a watch, persist
    /// it, and seed its baseline poll immediately (no alert spam for releases
    /// that already exist). Returns false when there is no finished query yet.
    pub(crate) fn save_current_search_as_watch(&mut self) -> bool {
        let q = self.search.last_query.trim().to_string();
        if q.is_empty() {
            return false;
        }
        let filters = FilterQuery::from_search(&self.search, &self.cfg);
        let id = self.cfg.next_watch_id;
        self.cfg.next_watch_id = id.saturating_add(1);
        let w = crate::watch::SavedWatch::new(id, &q, &self.search.cat, filters);
        self.cfg.watches.push(w);
        let idx = self.cfg.watches.len() - 1;
        let _ = save_cfg(&self.cfg);
        self.toast("Saved watch — polling in background", self.pal.yellow);
        self.refresh_watch(idx);
        true
    }

    /// Load a watch's query + category + filter snapshot back into the Search
    /// screen and run it. Clears its unseen counter. Returns false for a stale
    /// index (watch was deleted).
    pub(crate) fn open_watch_results(&mut self, idx: usize) -> bool {
        let Some(w) = self.cfg.watches.get(idx).cloned() else {
            return false;
        };
        if idx < self.watch.last_new.len() {
            self.watch.last_new[idx] = 0;
        }
        let q = &w.filters;
        self.cfg.filter_seed = if q.min_seed > 0 {
            q.min_seed.to_string()
        } else {
            String::new()
        };
        self.cfg.filter_size = if q.max_bytes > 0 {
            let gb = q.max_bytes as f64 / 1_073_741_824.0;
            if (gb.fract()).abs() < 1e-9 {
                format!("{}", gb as u64)
            } else {
                format!("{gb:.2}")
            }
        } else {
            String::new()
        };
        self.cfg.filter_year = if q.min_year > 0 {
            q.min_year.to_string()
        } else {
            String::new()
        };
        self.cfg.filter_text = q.text.clone();
        self.cfg.filter_res = q.res;
        self.cfg.filter_hdr = q.hdr;
        self.cfg.filter_x265 = q.x265;
        self.ui.filter_change_at = None;
        self.search.query = w.query.clone();
        self.search.cat = w.category.clone();
        self.set_tab(Tab::Search);
        self.do_search();
        true
    }

    /// One background fetch for watch `idx`. The worker owns a config clone and
    /// the watch snapshot; the UI only sees the id + rows via `poll_watches`.
    pub(crate) fn refresh_watch(&mut self, idx: usize) {
        self.watch.sync(self.cfg.watches.len());
        if idx >= self.cfg.watches.len() || self.watch.in_flight[idx] {
            return;
        }
        let Some(w) = self.cfg.watches.get(idx).cloned() else {
            return;
        };
        let id = w.id;
        let cfg = self.cfg.clone();
        let tx = self.watch.tx.clone();
        self.watch.in_flight[idx] = true;
        self.watch.last_refresh[idx] = Instant::now();
        self.watch.status[idx] = FeedStatus::Loading;
        self.watch.errors[idx] = None;
        crate::watch::start_fetch(cfg, w, id, tx);
    }

    /// Drain finished watch polls. A success runs `watch::apply_rows` (baseline
    /// seeds silently; later polls report new rows) and saves the config when
    /// `seen`/`seeded` changed. A failure increments the backoff counter. A
    /// worker that died without sending is reaped by `auto_refresh_watches`
    /// after FETCH_WATCHDOG, so a panic cannot wedge a watch forever.
    ///
    /// `window_focused`: toast always, desktop notification only when the
    /// window is not focused (or explicitly hidden to the tray).
    pub(crate) fn poll_watches(&mut self, window_focused: bool) {
        self.watch.sync(self.cfg.watches.len());
        while let Ok((id, res)) = self.watch.rx.try_recv() {
            let Some(idx) = self.cfg.watches.iter().position(|w| w.id == id) else {
                continue;
            };
            self.watch.in_flight[idx] = false;
            match res {
                Ok(rows) => {
                    let o = crate::watch::apply_watch_result(&mut self.cfg.watches[idx], rows);
                    self.watch.failures[idx] = 0;
                    self.watch.status[idx] = FeedStatus::Ok;
                    self.watch.errors[idx] = None;
                    if o.seeded {
                        let _ = save_cfg(&self.cfg);
                    }
                    if let Some((summary, body)) = o.alert {
                        let n = o.new_rows;
                        let q = self.cfg.watches[idx].query.clone();
                        self.watch.last_new[idx] = n;
                        let _ = save_cfg(&self.cfg);
                        self.toast(&format!("{n} new for \u{201c}{q}\u{201d}"), self.pal.accent);
                        let hidden = crate::WINDOW_HIDDEN.load(std::sync::atomic::Ordering::SeqCst);
                        if hidden || !window_focused {
                            self.notify_watch(&summary, &body);
                        }
                        crate::wake_ui();
                    }
                }
                Err(e) => {
                    self.watch.failures[idx] = self.watch.failures[idx].saturating_add(1);
                    self.watch.status[idx] = FeedStatus::Error;
                    self.watch.errors[idx] = Some(e);
                }
            }
        }
    }

    /// Wake when the next watch poll is due (0 when one is due now). Shares
    /// `rss_refresh_secs` and the RSS backoff curve; `in_flight` polls wake every
    /// 500 ms to drain their result.
    pub(crate) fn auto_refresh_watches(&mut self) -> Option<Duration> {
        let interval = self.cfg.rss_refresh_secs;
        self.watch.sync(self.cfg.watches.len());
        if interval == 0 {
            return None;
        }
        let interval = Duration::from_secs(interval);
        let now = Instant::now();
        let mut wake_in: Option<Duration> = None;
        let sooner = |d: Duration, cur: Option<Duration>| Some(cur.map_or(d, |c| c.min(d)));
        for i in 0..self.cfg.watches.len() {
            if !self.cfg.watches[i].enabled {
                continue;
            }
            if self.watch.in_flight[i] {
                if self.watch.last_refresh[i].elapsed() > crate::FETCH_WATCHDOG {
                    // The worker never reported: fail this attempt and let the
                    // normal backoff retry it.
                    self.watch.in_flight[i] = false;
                    self.watch.failures[i] = self.watch.failures[i].saturating_add(1);
                    self.watch.status[i] = FeedStatus::Error;
                    self.watch.errors[i] =
                        Some("No answer from the poll worker (timed out)".to_string());
                } else {
                    wake_in = sooner(Duration::from_millis(500), wake_in);
                    continue;
                }
            }
            let elapsed = now.saturating_duration_since(self.watch.last_refresh[i]);
            let wait = crate::watch::due_in(interval, self.watch.failures[i], elapsed);
            if wait.is_zero() {
                self.refresh_watch(i);
                wake_in = sooner(interval, wake_in);
            } else {
                wake_in = sooner(wait, wake_in);
            }
        }
        wake_in
    }

    pub(crate) fn poll_rss(&mut self) {
        // Drain completed background fetches (non-blocking; never touch the network on the UI thread)
        while let Ok((token, result)) = self.rss.rss_rx.try_recv() {
            self.rss.apply_fetch_result(token, result);
        }
        // Watchdog. A worker that panicked never sends, and the feed would sit
        // in Loading forever: `refresh_feed` early-returns on Loading and
        // auto-refresh only wakes to drain. Fail it so the backoff can retry.
        crate::rss::reap_stuck(
            &mut self.rss.rss_feeds,
            &self.rss.rss_last_refresh,
            RSS_WATCHDOG_MSG,
        );
    }

    /// Load the file list for one result (background; polled by `poll_pick`).
    /// Re-clicking the same row reuses nothing: a torrent's list can change
    /// between attempts, and this is a user-initiated action.
    /// `open` pops the chooser as soon as the list arrives (the user asked for
    /// the picker); `false` loads it quietly because the detail pane is showing
    /// the row and may never be asked for a file.
    pub(crate) fn pick_files(&mut self, title: &str, magnet: &str, link: Option<&str>, open: bool) {
        // A pick for another row supersedes this one: nobody will read its answer.
        if let Some(prev) = self.ui.pick.as_ref()
            && prev.loading
            && prev.magnet != magnet
        {
            crate::player::abandon(&prev.magnet);
            // Switching rows quickly abandons each listing in turn; `toast` replaces a
            // toast with the same text, so this can never stack.
            self.toast(PICK_STOPPED, self.pal.sub);
        }
        self.ui.pick = Some(PickFiles {
            key: title.to_string(),
            magnet: magnet.to_string(),
            loading: true,
            window: open,
            started: Some(std::time::Instant::now()),
            ..Default::default()
        });
        crate::player::list_files(
            &self.cfg,
            magnet.to_string(),
            link.map(str::to_string),
            self.ui.pick_tx.clone(),
        );
    }

    /// Drain a finished file listing into the picker.
    pub(crate) fn poll_pick(&mut self) {
        while let Ok(res) = self.ui.pick_rx.try_recv() {
            let Some(p) = self.ui.pick.as_mut() else {
                continue;
            };
            if p.cancelled {
                continue;
            }
            p.loading = false;
            match res {
                Ok(files) => {
                    p.files = files;
                    p.err = None;
                }
                Err(e) => p.err = Some(e),
            }
        }
    }

    /// The file index chosen for `title`, if its list is loaded. `None` keeps
    /// webtorrent's default (largest file).
    pub(crate) fn picked_file(&self, title: &str) -> Option<usize> {
        let p = self.ui.pick.as_ref().filter(|p| p.key == title)?;
        p.sel.and_then(|i| p.files.get(i)).map(|f| f.idx)
    }

    /// Auto-refresh enabled feeds whose `auto_refresh` flag is set.
    /// Re-checks every `cfg.rss_refresh_secs`; skips feeds already loading.
    ///
    /// Returns how long until this needs to run again, or `None` when there is
    /// nothing to wait for. The caller must turn that into a wake
    /// (`ctx.request_repaint_after`): the UI loop is otherwise parked while the
    /// app sits idle, so a timer only ever checked from the paint loop would
    /// never fire — feeds refreshed only while the user was interacting.
    pub(crate) fn auto_refresh_feeds(&mut self) -> Option<Duration> {
        // Keep timestamps in sync with the feed list (add/remove).
        while self.rss.rss_last_refresh.len() < self.rss.rss_feeds.len() {
            self.rss.rss_last_refresh.push(Instant::now());
        }
        self.rss.rss_last_refresh.truncate(self.rss.rss_feeds.len());
        let interval = self.cfg.rss_refresh_secs;
        if interval == 0 {
            return None;
        }
        let interval = Duration::from_secs(interval);
        // Shortest wait wins, so one wake serves every feed.
        let mut wake_in: Option<Duration> = None;
        let sooner = |d: Duration, cur: Option<Duration>| Some(cur.map_or(d, |c| c.min(d)));
        for i in 0..self.rss.rss_feeds.len() {
            let cfg = self.rss.rss_feeds[i].config.clone();
            if !cfg.enabled || !cfg.auto_refresh {
                continue;
            }
            if self.rss.rss_feeds[i].status == FeedStatus::Loading {
                // Fetch in flight: come back soon to drain the result.
                wake_in = sooner(Duration::from_millis(500), wake_in);
                continue;
            }
            // A feed that keeps failing is retried with a growing delay.
            let due = crate::rss::refresh_delay(interval, self.rss.rss_feeds[i].failures);
            let elapsed = self.rss.rss_last_refresh[i].elapsed();
            if elapsed >= due {
                self.refresh_feed(i);
                // The timestamp was just reset by refresh_feed.
                wake_in = sooner(due, wake_in);
            } else {
                wake_in = sooner(due - elapsed, wake_in);
            }
        }
        wake_in
    }

    pub(crate) fn add_fav_from_rss(&mut self, item: &RssItem) {
        if self.is_fav(&item.title) {
            self.toast("Already in Favorites", self.pal.yellow);
            return;
        }
        self.cfg.favorites.push(Favorite {
            title: item.title.clone(),
            magnet: item.magnet.clone(),
            link: item.link.clone(),
            tracker: item.tracker.clone(),
            size: item.size,
            seeders: item.seeders,
            saved_at: now_str(),
        });
        let _ = save_cfg(&self.cfg);
        self.toast("Saved to Favorites", self.pal.yellow);
    }

    pub(crate) fn cur_state(&self) -> SearchState {
        lock_or_recover(&self.search.state).clone()
    }
    /// Cheap snapshot of the current results (Arc refcount bump — no deep
    /// copy). The vec inside is never mutated after publication.
    pub(crate) fn all_results(&self) -> Arc<Vec<TorrentResult>> {
        lock_or_recover(&self.search.results).clone()
    }
    /// Collapse cross-tracker duplicates **into the stored results** once a
    /// search finishes. Doing it per-frame in `compute_view` left every counter
    /// (header badge, status line) reporting the pre-dedupe number while the
    /// table showed fewer rows — the user saw "8 results" over a 7-row table.
    pub(crate) fn finalize_results(&self) {
        if !self.cfg.dedupe {
            return;
        }
        let mut g = lock_or_recover(&self.search.results);
        let deduped = dedupe_best_seeded(group_by_infohash((**g).clone()));
        if deduped.len() == g.len() {
            return;
        }
        *g = std::sync::Arc::new(deduped);
        let n = g.len();
        drop(g);
        *lock_or_recover(&self.search.count) = n;
    }

    pub(crate) fn total_count(&self) -> usize {
        *lock_or_recover(&self.search.count)
    }

    /// Filter+sort the current results ONCE per frame. Every consumer in the
    /// frame (search tab, detail panel, batch handlers) shares this view —
    /// previously each recomputed its own clone+sort, up to 4× per frame.
    pub(crate) fn compute_view(&mut self) -> ResultsView {
        let raw = self.all_results();
        let raw_total = raw.len();
        // Filters + sort + page size + result count, mixed with the identity of
        // the result set itself: same count but different rows must not hit.
        let key = self.view_signature();
        let q = FilterQuery::from_search(&self.search, &self.cfg);
        let (col, dir) = (self.search.s_col.clone(), self.search.s_dir.clone());
        let sorted = self.view_cache.get(key, &raw, || {
            let mut out: Vec<_> = raw
                .iter()
                .filter(|r| matches_filters(r, &q))
                .cloned()
                .collect();
            sort_rows(&mut out, &col, &dir);
            out
        });
        ResultsView { raw_total, sorted }
    }

    pub(crate) fn max_pages(&self, n: usize) -> usize {
        page_count(n, self.cfg.page_size)
    }

    pub(crate) fn page_slice<'a>(&self, v: &'a [TorrentResult]) -> &'a [TorrentResult] {
        let (s, e) = page_bounds(v.len(), self.cfg.page_size, self.search.page);
        &v[s..e]
    }

    pub(crate) fn cat_chips(results: &[TorrentResult], pal: &Pal) -> Vec<(String, usize, Color32)> {
        let mut map: std::collections::BTreeMap<String, usize> = Default::default();
        for r in results {
            let c = r
                .category_desc
                .as_deref()
                .and_then(|c| c.split('/').next())
                .unwrap_or("Other")
                .trim()
                .to_string();
            *map.entry(c).or_insert(0) += 1;
        }
        let mut v: Vec<_> = map
            .into_iter()
            .map(|(k, n)| {
                let col = cat_col_on(&k, pal);
                (k, n, col)
            })
            .collect();
        v.sort_by_key(|b| std::cmp::Reverse(b.1));
        v.truncate(7);
        v
    }

    /// Cheap signature of everything that decides which torrent sits at which row
    /// (filters, sort, page, page size, result count). Compared once per frame so
    /// row-indexed selection can be dropped when the view changes underneath it.
    pub(crate) fn view_signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.search.cat.hash(&mut h);
        self.cfg.filter_text.hash(&mut h);
        self.cfg.filter_seed.hash(&mut h);
        self.cfg.filter_size.hash(&mut h);
        self.cfg.filter_year.hash(&mut h);
        self.cfg.filter_res.map(|r| r as u8).hash(&mut h);
        self.cfg.filter_hdr.hash(&mut h);
        self.cfg.filter_x265.hash(&mut h);
        (self.search.s_col.clone() as u8).hash(&mut h);
        (self.search.s_dir.clone() as u8).hash(&mut h);
        self.search.page.hash(&mut h);
        self.cfg.page_size.hash(&mut h);
        lock_or_recover(&self.search.count).hash(&mut h);
        h.finish()
    }

    /// Drop row-keyed selection state. `selected`, `sel_set` and the detail panel
    /// all address rows by index, so after any reorder/reslice they would point at
    /// a different torrent — the highlight moves, F/Enter/M act on the wrong item,
    /// and a batch copy would export torrents the user never ticked.
    pub(crate) fn clear_row_selection(&mut self) {
        self.close_detail();
        self.ui.detail_row = None;
        self.ui.sel_set.clear();
        self.ui.hovered = None;
    }

    /// Open or close the Settings panel, seeding the numeric edit buffers from the
    /// config. They cannot be derived per frame (see `timeout_buf`).
    pub(crate) fn set_settings_open(&mut self, open: bool) {
        self.ui.show_settings = open;
        if open {
            self.ui.timeout_buf = self.cfg.timeout_secs.to_string();
            self.ui.rss_secs_buf = self.cfg.rss_refresh_secs.to_string();
        }
    }

    pub(crate) fn export_csv(&mut self, rows: &[TorrentResult]) {
        let path = dirs::download_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("."))
            .join(format!(
                "torrentx_{}.csv",
                self.search.last_query.replace(' ', "_").replace('/', "-")
            ));
        let picked = csv_picks(rows, &self.ui.sel_set);
        let mut out = "Title,Tracker,Category,Size,Seeders,Leechers,Date\n".to_string();
        for r in &picked {
            out.push_str(&format!(
                "{},{},{},{},{},{},{}\n",
                csv_safe(&r.title),
                csv_safe(r.tracker.as_deref().unwrap_or("")),
                csv_safe(r.category_desc.as_deref().unwrap_or("")),
                csv_esc(&r.size.map(fmt_size).unwrap_or_default()),
                r.seeders.unwrap_or(0),
                r.peers.unwrap_or(0),
                csv_safe(&r.publish_date.as_deref().map(time_ago).unwrap_or_default()),
            ));
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match fs::write(&path, out) {
            Ok(()) => {
                let _ = open::that(&path);
                self.toast(
                    &format!("Exported {name} ({} rows)", picked.len()),
                    self.pal.green,
                );
            }
            Err(e) => self.toast(&format!("Export failed: {e}"), self.pal.red),
        }
    }

    pub(crate) fn apply_theme(&mut self, ctx: &egui::Context) {
        let sig = (
            self.cfg.theme.clone(),
            self.cfg.accent,
            self.cfg.font_size.to_bits(),
        );
        if self.ui.theme_applied.as_ref() == Some(&sig) {
            return;
        }
        self.ui.theme_applied = Some(sig);
        load_cjk_fonts(ctx); // once (OnceLock inside)
        let p = &self.pal;
        let mut vis = if p.light {
            Visuals::light()
        } else {
            Visuals::dark()
        };
        vis.panel_fill = p.bg;
        vis.window_fill = p.bg;
        vis.faint_bg_color = p.surface;
        vis.extreme_bg_color = p.hdr;
        vis.widgets.noninteractive.bg_fill = p.surface;
        vis.widgets.inactive.bg_fill = p.surface;
        vis.widgets.hovered.bg_fill = p.surface2;
        vis.widgets.active.bg_fill = p.accent;
        vis.selection.bg_fill = tint(p.accent, 50);
        vis.override_text_color = Some(p.text);
        vis.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.dim);
        vis.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.sub);
        vis.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.glass_border);
        vis.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.glass_border);
        // Focus/hover states: a focused text field draws its frame with
        // `selection.stroke`, so this is the one accent focus ring everywhere;
        // hover stays a plain border so it does not compete with focus.
        vis.selection.stroke = Stroke::new(1.0_f32, p.accent);
        vis.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
        vis.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.glass_hi);
        let rn = egui::CornerRadius::same(crate::ui::R_LG as u8);
        vis.widgets.noninteractive.corner_radius = rn;
        vis.widgets.inactive.corner_radius = rn;
        vis.widgets.hovered.corner_radius = rn;
        vis.widgets.active.corner_radius = rn;
        ctx.set_visuals(vis);
        // Buttons resolve their visuals from their class (see ui::button_theme):
        // re-registered on every theme change so the palette is the only input.
        ctx.replace_widget_theme(crate::ui::button_theme::ButtonTheme {
            pal: self.pal.clone(),
            fs: self.cfg.font_size,
        });
        // Labels must NOT be text-selectable: with the egui default
        // `selectable_labels = true`, every Label silently senses click+drag
        // over its text galley, which sits ON TOP of our row `ui.interact`
        // click layers and swallows clicks on text. Disable it so row clicks
        // land everywhere (we never need in-table text selection).
        ctx.all_styles_mut(|s| s.interaction.selectable_labels = false);
    }
}

#[cfg(test)]
mod font_tests {
    const JP: &[u8] = include_bytes!("../assets/NotoSansCJKjp-subset.otf");
    const KR: &[u8] = include_bytes!("../assets/NotoSansKR-subset.otf");

    fn font(bytes: &[u8], what: &str) -> ab_glyph::FontVec {
        ab_glyph::FontVec::try_from_vec(bytes.to_vec())
            .unwrap_or_else(|e| panic!("{what} must parse as a single-face font: {e}"))
    }

    /// The README promises CJK titles render; ab_glyph silently draws .notdef
    /// (tofu) for a missing glyph. So assert coverage per script: a regenerated
    /// subset that drops kana, Han or Hangul fails here instead of shipping.
    #[test]
    fn bundled_fonts_cover_the_promised_scripts() {
        use ab_glyph::Font;
        let jp = font(JP, "JP subset");
        let kr = font(KR, "KR subset");
        for c in "日本語のアニメ".chars() {
            assert_ne!(jp.glyph_id(c).0, 0, "JP subset lacks {c:?}");
        }
        for c in "中文电影".chars() {
            assert_ne!(jp.glyph_id(c).0, 0, "JP subset lacks Han {c:?}");
        }
        for c in "한글드라마".chars() {
            assert_ne!(kr.glyph_id(c).0, 0, "KR subset lacks {c:?}");
        }
        // Fullwidth punctuation and CJK punctuation appear in real titles.
        for c in "：！？（）".chars() {
            assert_ne!(jp.glyph_id(c).0, 0, "JP subset lacks punctuation {c:?}");
        }
        // Disjoint faces: Hangul must come from KR, Han from JP. If they ever
        // overlap, a broken glyph in one face could silently mask the other.
        assert_eq!(jp.glyph_id('한').0, 0, "Hangul must come from the KR face");
        assert_eq!(kr.glyph_id('日').0, 0, "Han must come from the JP face");
    }
}

#[cfg(test)]
mod clear_tests {
    use super::*;

    /// Clearing must undo the whole search, not just the text: the table and the
    /// status line used to keep describing the old query, and a fan-out still in
    /// flight could publish its rows afterwards.
    #[test]
    fn clearing_drops_the_results_and_invalidates_in_flight_workers() {
        let mut app = App::default();
        app.search.query = "iso".into();
        app.search.last_query = "iso".into();
        *lock_or_recover(&app.search.count) = 7;
        *lock_or_recover(&app.search.state) = SearchState::Searching;
        let epoch = app.search.epoch.load(Ordering::Relaxed);

        app.clear_search();

        assert!(app.search.query.is_empty());
        assert!(app.search.last_query.is_empty());
        assert_eq!(*lock_or_recover(&app.search.count), 0);
        assert!(lock_or_recover(&app.search.results).is_empty());
        assert!(matches!(
            *lock_or_recover(&app.search.state),
            SearchState::Idle
        ));
        assert!(
            app.search.epoch.load(Ordering::Relaxed) > epoch,
            "a worker from before the clear must be stale now"
        );
    }
}

#[cfg(test)]
mod csv_pick_tests {
    use super::{TorrentResult, csv_picks};
    use std::collections::HashSet;

    fn row(title: &str) -> TorrentResult {
        TorrentResult {
            title: title.to_string(),
            ..Default::default()
        }
    }

    /// Ticks win; no ticks keeps the documented "whole filtered view" behaviour.
    #[test]
    fn csv_exports_the_ticked_rows_or_everything() {
        let rows = vec![row("a"), row("b"), row("c"), row("d")];
        let none: HashSet<usize> = HashSet::new();
        assert_eq!(csv_picks(&rows, &none).len(), 4, "no ticks must export all");

        let some: HashSet<usize> = [1usize, 3].into_iter().collect();
        let picked: Vec<_> = csv_picks(&rows, &some)
            .iter()
            .map(|r| r.title.as_str())
            .collect();
        assert_eq!(picked, vec!["b", "d"], "export must follow the ticks");

        // A tick left over from a longer list must not panic or invent a row.
        let stale: HashSet<usize> = [9usize].into_iter().collect();
        assert!(csv_picks(&rows, &stale).is_empty());
    }
}

#[cfg(test)]
mod indexer_watchdog_tests {
    use super::{App, NetState};
    use std::time::{Duration, Instant};

    /// A worker that died leaves `indexers_loading` set. The reap must clear it
    /// and back off, or the picker can never be reloaded: `refresh_indexers`
    /// early-returns on the flag and the automatic retry is gated on it too.
    #[test]
    fn a_dead_indexer_fetch_is_reaped_and_backed_off() {
        let mut net = NetState {
            indexers_loading: true,
            indexers_started: Some(Instant::now() - crate::FETCH_WATCHDOG - Duration::from_secs(1)),
            ..NetState::default()
        };

        App::reap_indexers(&mut net);

        assert!(
            !net.indexers_loading,
            "the flag must clear or every retry stays blocked"
        );
        assert_eq!(net.jackett_ok, Some(false), "reported as unreachable");
        assert!(
            net.indexers_retry_at.is_some(),
            "must back off before retrying"
        );
        assert!(
            net.indexers_started.is_none(),
            "the timestamp must not linger"
        );
    }

    /// A fetch still inside its budget is left alone — reaping it would kill a
    /// request that is legitimately in flight.
    #[test]
    fn a_live_indexer_fetch_is_not_reaped() {
        let mut net = NetState {
            indexers_loading: true,
            indexers_started: Some(Instant::now()),
            ..NetState::default()
        };

        App::reap_indexers(&mut net);

        assert!(net.indexers_loading, "a live fetch must keep running");
        assert!(
            net.indexers_retry_at.is_none(),
            "no backoff while in flight"
        );
        assert!(net.indexers_started.is_some());
    }

    /// Nothing in flight: the reap is a no-op, including with no timestamp.
    #[test]
    fn an_idle_state_is_untouched() {
        let mut net = NetState::default();
        App::reap_indexers(&mut net);
        assert!(!net.indexers_loading);
        assert!(net.indexers_retry_at.is_none());
        assert!(net.jackett_ok.is_none());
    }
}

#[cfg(test)]
mod conn_ui_tests {
    use super::ConnUi;
    use crate::config::Config;
    use crate::conncheck::Service;

    #[test]
    fn each_service_keeps_its_own_test_result_and_signature() {
        let mut c = ConnUi::new();
        let tx = c.tx.clone();
        let sig = Service::Jackett.signature(&Config::default());
        c.in_flight_sig = Some(sig);
        tx.send((Service::Jackett, Ok("jackett ok".into())))
            .unwrap();
        c.poll();
        assert_eq!(
            c.results.get(&Service::Jackett),
            Some(&(sig, Ok("jackett ok".to_string())))
        );
        c.in_flight_sig = Some(sig);
        tx.send((Service::TorrServer, Err("torr down".into())))
            .unwrap();
        c.poll();
        assert_eq!(
            c.results.get(&Service::TorrServer),
            Some(&(sig, Err("torr down".to_string())))
        );
        assert!(!c.results.contains_key(&Service::Prowlarr));
        let mut cfg = Config::default();
        let before = Service::Jackett.signature(&cfg);
        cfg.api_key = "changed".into();
        assert_ne!(before, Service::Jackett.signature(&cfg));
    }
}

#[cfg(test)]
mod watch_ui_tests {
    use super::WatchUi;
    use crate::rss::FeedStatus;

    #[test]
    fn removing_a_watch_drops_only_its_slot() {
        let mut u = WatchUi::new(2);
        u.status[0] = FeedStatus::Ok;
        u.in_flight[0] = true;
        u.failures[0] = 2;
        u.status[1] = FeedStatus::Error;
        u.failures[1] = 4;
        u.last_new[1] = 7;
        u.remove(0);
        assert_eq!(u.status.len(), 1);
        assert!(matches!(u.status[0], FeedStatus::Error));
        assert!(!u.in_flight[0]);
        assert_eq!(u.failures[0], 4);
        assert_eq!(u.last_new[0], 7);
    }
}

#[cfg(test)]
mod rss_ui_tests {
    use super::RssUi;
    use crate::rss::{FeedStatus, RssFeedConfig};

    #[test]
    fn remove_feed_keeps_selection_edit_index_and_timestamps_aligned() {
        let mut ui = RssUi::new(&[
            RssFeedConfig::new_default(),
            RssFeedConfig::new_default(),
            RssFeedConfig::new_default(),
        ]);
        ui.rss_selected = 2;
        ui.rss_edit_idx = Some(2);
        ui.rss_detail = Some(2);
        assert!(ui.remove_feed(0).is_some());
        assert_eq!(ui.rss_feeds.len(), 2);
        assert_eq!(ui.rss_last_refresh.len(), 2);
        assert_eq!(ui.rss_selected, 1);
        assert_eq!(ui.rss_edit_idx, Some(1));
        assert!(ui.rss_detail.is_none());
        // Removing the feed being edited clears the edit form.
        assert!(ui.remove_feed(1).is_some());
        assert_eq!(ui.rss_selected, 0);
        assert!(ui.rss_edit_idx.is_none());
    }

    #[test]
    fn fetch_results_survive_a_shifted_feed_index_and_drop_deleted_tokens() {
        let mut ui = RssUi::new(&[RssFeedConfig::new_default(), RssFeedConfig::new_default()]);
        ui.rss_feeds[0].fetch_token = 1;
        ui.rss_feeds[1].fetch_token = 2;
        ui.rss_feeds.remove(0);
        ui.apply_fetch_result(2, Ok(vec![]));
        assert!(matches!(ui.rss_feeds[0].status, FeedStatus::Ok));
        ui.apply_fetch_result(1, Err("late".into()));
        assert!(matches!(ui.rss_feeds[0].status, FeedStatus::Ok));
    }
}
