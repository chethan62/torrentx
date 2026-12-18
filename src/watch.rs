//! Saved searches ("watches"): pure model, filter snapshot, dedupe/baseline
//! logic, and a backend-agnostic fetch. No UI state and no thread spawning here
//! — the poller lands in `app.rs`; everything in this module is testable
//! without a live server.
//!
//! A watch remembers the query, category and the nine filter values it was
//! saved with. The first successful poll seeds the seen-set (no alert spam for
//! releases that already existed); later polls return only rows whose
//! `jackett::dedupe_key(title)` is not in `seen`.
//!
//! ponytail: `seen` is a capped linear list (SEEN_CAP) trimmed from the front,
//! not a bloom filter. A torrent pushed past the cap can re-notify once if it
//! resurfaces after 500 newer items — swap in a bounded ring keyed by hash if
//! that ever proves noisy.

use crate::app::{FilterQuery, matches_filters};
use crate::config::Config;
use crate::jackett::{SearchCtx, TorrentResult, dedupe_key, fetch_rows};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How many dedupe keys one watch remembers before the oldest are evicted.
pub(crate) const SEEN_CAP: usize = 500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SavedWatch {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) query: String,
    /// UI category label, e.g. "All" or "Movies" (mapped by the fetch path).
    pub(crate) category: String,
    pub(crate) enabled: bool,
    /// Snapshot of the result filters at save time (same rules live filtering
    /// uses, via `matches_filters`).
    pub(crate) filters: FilterQuery,
    /// False until the first successful poll has seeded `seen`.
    pub(crate) seeded: bool,
    /// Dedupe keys, newest last, capped at SEEN_CAP.
    pub(crate) seen: Vec<String>,
}

impl SavedWatch {
    /// A fresh, enabled watch for the current Search state. `All` (or an empty
    /// category) keeps the plain query as its name; a specific category is
    /// appended so two watches on the same query stay distinguishable.
    pub(crate) fn new(id: u64, query: &str, category: &str, filters: FilterQuery) -> Self {
        let q = query.trim();
        let cat = category.trim();
        let name = if cat.is_empty() || cat.eq_ignore_ascii_case("All") {
            q.to_string()
        } else {
            format!("{q} · {cat}")
        };
        Self {
            id,
            name,
            query: q.to_string(),
            category: if cat.is_empty() {
                "All".into()
            } else {
                cat.to_string()
            },
            enabled: true,
            filters,
            seeded: false,
            seen: Vec::new(),
        }
    }
}

impl Default for SavedWatch {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            query: String::new(),
            category: "All".into(),
            enabled: true,
            filters: FilterQuery::default(),
            seeded: false,
            seen: Vec::new(),
        }
    }
}

/// One poll's outcome, computed without UI or network.
#[derive(Debug, Default)]
pub(crate) struct WatchDelta {
    /// Filtered, deduped rows whose key was not in `seen` (never set on the
    /// baseline poll).
    pub(crate) new_rows: Vec<TorrentResult>,
    /// True when this poll was the baseline (seeded `seen`, never alerts).
    pub(crate) seeded: bool,
}

/// Filter one poll's rows with the watch snapshot, dedupe by title key within
/// the poll, apply the baseline rule, and record unseen keys into `seen`.
pub(crate) fn apply_rows(w: &mut SavedWatch, rows: Vec<TorrentResult>) -> WatchDelta {
    // (key, row) pairs survive both the local dedupe and the seen-set check.
    let mut pairs: Vec<(String, TorrentResult)> = Vec::new();
    for r in rows {
        if !matches_filters(&r, &w.filters) {
            continue;
        }
        let key = dedupe_key(&r.title);
        if pairs.iter().any(|(k, _)| *k == key) {
            continue;
        }
        pairs.push((key, r));
    }

    if !w.seeded {
        w.seen.extend(pairs.into_iter().map(|(k, _)| k));
        cap_seen(&mut w.seen);
        w.seeded = true;
        return WatchDelta {
            new_rows: Vec::new(),
            seeded: true,
        };
    }

    let mut fresh_keys: Vec<String> = Vec::new();
    let mut new_rows: Vec<TorrentResult> = Vec::new();
    for (key, row) in pairs {
        if w.seen.iter().any(|k| k == &key) || fresh_keys.contains(&key) {
            continue;
        }
        fresh_keys.push(key);
        new_rows.push(row);
    }
    w.seen.extend(fresh_keys);
    cap_seen(&mut w.seen);
    WatchDelta {
        new_rows,
        seeded: false,
    }
}

/// One successful poll folded into UI-visible output: how many new rows,
/// whether this was the baseline, and the alert (summary, body) when there are
/// new matches.
#[derive(Debug, Default)]
pub(crate) struct WatchOutcome {
    pub(crate) new_rows: usize,
    pub(crate) seeded: bool,
    pub(crate) alert: Option<(String, String)>,
}

/// Apply one poll result to a watch and derive the alert. Pure: App only shows
/// the toast / desktop notification from `alert` and saves when `seeded` or
/// `new_rows > 0`.
pub(crate) fn apply_watch_result(w: &mut SavedWatch, rows: Vec<TorrentResult>) -> WatchOutcome {
    let query = w.query.clone();
    let d = apply_rows(w, rows);
    let alert = alert_text(&query, &d.new_rows);
    WatchOutcome {
        new_rows: d.new_rows.len(),
        seeded: d.seeded,
        alert,
    }
}

/// Desktop-notification text for new matches: summary names the count and
/// query; body previews the first title (truncated on a char boundary) and
/// counts the rest. Only the title is used — never magnet links or credentials.
pub(crate) fn alert_text(query: &str, rows: &[TorrentResult]) -> Option<(String, String)> {
    let n = rows.len();
    if n == 0 {
        return None;
    }
    let summary = format!(
        "TorrentX \u{2014} {n} new {} for \u{201c}{query}\u{201d}",
        if n == 1 { "match" } else { "matches" }
    );
    let mut body = truncate_chars(rows[0].title.trim(), 80);
    if body.is_empty() {
        body = "New release".into();
    }
    if n > 1 {
        body.push_str(&format!("  \u{00b7}  +{} more", n - 1));
    }
    Some((summary, body))
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}

/// Trim the oldest keys so `seen` never grows past `SEEN_CAP`.
fn cap_seen(seen: &mut Vec<String>) {
    if seen.len() > SEEN_CAP {
        let drop_n = seen.len() - SEEN_CAP;
        seen.drain(0..drop_n);
    }
}

/// One-line description of the active filters in a watch snapshot (only
/// non-default fields; "no filters" when everything is at defaults).
pub(crate) fn filter_summary(q: &FilterQuery) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !q.text.is_empty() {
        parts.push(format!("text \u{201c}{}\u{201d}", q.text));
    }
    if q.min_seed > 0 {
        parts.push(format!("\u{2265} {} seeds", q.min_seed));
    }
    if q.max_bytes > 0 {
        let gb = q.max_bytes as f64 / 1_073_741_824.0;
        parts.push(if (gb.fract()).abs() < 1e-9 {
            format!("\u{2264} {} GB", gb as u64)
        } else {
            format!("\u{2264} {gb:.2} GB")
        });
    }
    if q.min_year > 0 {
        parts.push(format!("year \u{2265} {}", q.min_year));
    }
    if !q.tracker.is_empty() {
        parts.push(format!("tracker {}", q.tracker));
    }
    if q.health != crate::jackett::Hlth::All {
        parts.push(format!("health {}", q.health.label()));
    }
    if let Some(res) = q.res {
        parts.push(
            match res {
                crate::filters::Res::Uhd => "4K",
                crate::filters::Res::Fhd => "1080p",
                crate::filters::Res::Hd => "720p",
                crate::filters::Res::Sd => "SD",
            }
            .to_string(),
        );
    }
    if q.hdr {
        parts.push("HDR".into());
    }
    if q.x265 {
        parts.push("x265".into());
    }
    if parts.is_empty() {
        "no filters".into()
    } else {
        parts.join(" \u{00b7} ")
    }
}

/// How long until this watch is due. Zero means "poll now". The backoff is
/// the RSS one (`rss::refresh_delay`: doubles on consecutive failures, capped
/// at 30 min), so one broken source cannot turn a 10-minute watch into a
/// request loop.
pub(crate) fn due_in(interval: Duration, failures: u32, elapsed: Duration) -> Duration {
    crate::rss::refresh_delay(interval, failures).saturating_sub(elapsed)
}

/// Targets for a watch poll without needing a catalogue: one server-wide
/// "all" when a server is configured (Prowlarr active, or a non-empty Jackett
/// URL), plus the built-in native sources and every user JSON indexer id.
pub(crate) fn targets(cfg: &Config) -> Vec<String> {
    let mut out = Vec::new();
    if cfg.prowlarr_active() || !cfg.jackett_url.trim().is_empty() {
        out.push("all".to_string());
    }
    for id in crate::sources::native_ids() {
        if cfg
            .disabled_indexers
            .iter()
            .any(|d| d.eq_ignore_ascii_case(&id))
        {
            continue;
        }
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&id)) {
            out.push(id);
        }
    }
    out
}

/// Blocking fetch for one watch. Uses the same `SearchCtx` dispatch as the
/// Search screen (`fetch_rows`: user JSON indexer → native → Prowlarr →
/// Jackett). A failure on one target is recorded but does not discard rows
/// from another; if every target fails the first error is returned.
pub(crate) fn fetch_watch(cfg: &Config, w: &SavedWatch) -> Result<Vec<TorrentResult>, String> {
    fetch_watch_targets(cfg, w, &targets(cfg))
}

fn fetch_watch_targets(
    cfg: &Config,
    w: &SavedWatch,
    targets: &[String],
) -> Result<Vec<TorrentResult>, String> {
    let mut ctx = SearchCtx::new(
        &cfg.jackett_url,
        &cfg.api_key,
        &w.query,
        &w.category,
        cfg.timeout_secs,
        cfg.dedupe,
    );
    if cfg.prowlarr_active() {
        ctx = ctx.with_prowlarr(&cfg.prowlarr_url, &cfg.prowlarr_key);
    }
    let mut rows: Vec<TorrentResult> = Vec::new();
    let mut first_err: Option<String> = None;
    for idx in targets {
        match fetch_rows(&ctx, idx) {
            Ok(mut r) => rows.append(&mut r),
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    if rows.is_empty()
        && let Some(e) = first_err
    {
        return Err(e);
    }
    Ok(rows)
}

/// Spawn one background poll. The worker owns a config clone + watch snapshot
/// and only reports `(id, result)` through the channel; the UI thread applies
/// `apply_rows` and saves. One spawn site, audited in docs/background-threads.md.
pub(crate) fn start_fetch(
    cfg: Config,
    w: SavedWatch,
    id: u64,
    tx: std::sync::mpsc::Sender<(u64, Result<Vec<TorrentResult>, String>)>,
) {
    std::thread::spawn(move || {
        let result = fetch_watch(&cfg, &w);
        let _ = tx.send((id, result));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::Res;
    use crate::jackett::{Hlth, TorrentResult};
    use serde_json::json;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn row(title: &str, seeders: u32) -> TorrentResult {
        TorrentResult {
            title: title.into(),
            seeders: Some(seeders),
            ..TorrentResult::default()
        }
    }

    fn watch() -> SavedWatch {
        SavedWatch {
            query: "dune".into(),
            name: "dune".into(),
            ..SavedWatch::default()
        }
    }

    #[test]
    fn saved_watch_and_filter_snapshot_round_trip_through_json() {
        let mut w = watch();
        w.id = 7;
        w.category = "Movies".into();
        w.filters = FilterQuery {
            min_seed: 10,
            max_bytes: 4_294_967_296,
            min_year: 2020,
            tracker: "1337".into(),
            text: "dune".into(),
            health: Hlth::Good,
            res: Some(Res::Uhd),
            hdr: true,
            x265: true,
        };
        w.seen = vec!["a|b|c".into()];
        w.seeded = true;
        let j = serde_json::to_string(&w).unwrap();
        let back: SavedWatch = serde_json::from_str(&j).unwrap();
        assert_eq!(back, w);
        // Enum snapshots stay readable in config.json (lowercase, same as the
        // filter fields in Config).
        assert!(j.contains("\"health\":\"good\""));
        assert!(j.contains("\"res\":\"uhd\""));
        // Missing fields in a hand-edited/older watch fall back to Default.
        let partial: SavedWatch = serde_json::from_value(json!({"id": 9, "query": "x"})).unwrap();
        assert_eq!(partial.id, 9);
        assert!(partial.enabled);
        assert_eq!(partial.category, "All");
        assert_eq!(partial.filters, FilterQuery::default());
        assert!(!partial.seeded);
        assert!(partial.seen.is_empty());
    }

    #[test]
    fn new_watch_names_and_defaults() {
        let filters = FilterQuery {
            min_seed: 7,
            ..FilterQuery::default()
        };
        let w = SavedWatch::new(3, "  dune  ", "All", filters.clone());
        assert_eq!(w.id, 3);
        assert_eq!(w.name, "dune");
        assert_eq!(w.query, "dune");
        assert_eq!(w.category, "All");
        assert!(w.enabled);
        assert_eq!(w.filters, filters);
        assert!(!w.seeded);
        assert!(w.seen.is_empty());

        let w = SavedWatch::new(4, "dune", "Movies", FilterQuery::default());
        assert_eq!(w.name, "dune · Movies");
        assert_eq!(w.category, "Movies");
    }

    #[test]
    fn filter_query_default_matches_none() {
        assert_eq!(FilterQuery::default(), FilterQuery::none());
    }

    #[test]
    fn first_poll_seeds_silently_then_only_unseen_rows_are_new() {
        let mut w = watch();
        let d = apply_rows(
            &mut w,
            vec![
                row("Dune 2021 2160p HDR x265", 10),
                row("Dune 2021 1080p WEB-DL x264", 40),
                row("Arrival 2016 1080p", 5),
            ],
        );
        assert!(d.seeded, "first successful poll is the baseline");
        assert!(d.new_rows.is_empty(), "baseline must never alert");
        assert!(w.seeded);
        assert_eq!(w.seen.len(), 3);

        // Identical page again: nothing new.
        let d = apply_rows(
            &mut w,
            vec![
                row("Dune 2021 2160p HDR x265", 10),
                row("Dune 2021 1080p WEB-DL x264", 40),
                row("Arrival 2016 1080p", 5),
            ],
        );
        assert!(!d.seeded);
        assert!(d.new_rows.is_empty());

        // One fresh release arrives.
        let d = apply_rows(
            &mut w,
            vec![
                row("Dune 2021 2160p HDR x265", 10),
                row("Dune Part Two 2024 2160p WEB-DL DV HDR10 x265", 99),
            ],
        );
        assert_eq!(d.new_rows.len(), 1);
        assert!(d.new_rows[0].title.contains("Dune Part Two"));

        // Re-polling the new row does not notify a second time.
        let d = apply_rows(
            &mut w,
            vec![row("Dune Part Two 2024 2160p WEB-DL DV HDR10 x265", 99)],
        );
        assert!(d.new_rows.is_empty());
    }

    #[test]
    fn rows_failing_the_filter_snapshot_never_seed_or_alert() {
        let mut w = watch();
        w.filters = FilterQuery {
            res: Some(Res::Uhd),
            hdr: true,
            x265: true,
            ..FilterQuery::default()
        };
        let d = apply_rows(
            &mut w,
            vec![
                row("Dune 2021 2160p HDR x265", 50),
                row("Dune 2021 1080p x264", 99),
            ],
        );
        assert!(d.seeded);
        assert!(d.new_rows.is_empty());
        assert_eq!(w.seen.len(), 1, "only the 4K HDR x265 row is tracked");

        // New 1080p row fails the filter -> no alert and not recorded.
        let d = apply_rows(&mut w, vec![row("Dune 2024 1080p x264", 80)]);
        assert!(d.new_rows.is_empty());
        assert_eq!(w.seen.len(), 1);

        // New matching row alerts.
        let d = apply_rows(&mut w, vec![row("Dune 2024 2160p HDR x265", 80)]);
        assert_eq!(d.new_rows.len(), 1);
    }

    #[test]
    fn duplicate_title_in_one_poll_is_one_new_row() {
        let mut w = watch();
        let _ = apply_rows(&mut w, vec![]);
        assert!(w.seeded, "an empty baseline still marks seeded");
        let mut a = row("Dune 2021 1080p WEB-DL", 90);
        a.tracker = Some("tracker-a".into());
        let mut b = row("Dune 2021 1080p WEB-DL", 30);
        b.tracker = Some("tracker-b".into());
        let d = apply_rows(&mut w, vec![a, b]);
        assert_eq!(d.new_rows.len(), 1);
        assert_eq!(w.seen.len(), 1);
    }

    #[test]
    fn seen_list_keeps_the_newest_500_keys() {
        let mut w = watch();
        let rows: Vec<TorrentResult> = (0..(SEEN_CAP + 1))
            .map(|i| row(&format!("release item {i} 1080p"), 10))
            .collect();
        let d = apply_rows(&mut w, rows);
        assert!(d.seeded);
        assert_eq!(w.seen.len(), SEEN_CAP);
        let oldest = dedupe_key("release item 0 1080p");
        assert!(
            !w.seen.iter().any(|k| k == &oldest),
            "oldest key evicted past the cap"
        );
        let newest = dedupe_key("release item 500 1080p");
        assert_eq!(w.seen.last(), Some(&newest));

        // One more new release keeps the cap.
        let d = apply_rows(&mut w, vec![row("fresh release 501 1080p", 7)]);
        assert_eq!(d.new_rows.len(), 1);
        assert_eq!(w.seen.len(), SEEN_CAP);
    }

    #[test]
    fn targets_include_server_all_and_native_sources_only_when_configured() {
        let cfg = Config::default();
        let t = targets(&cfg);
        assert!(t.iter().any(|s| s == "all"));
        assert!(t.iter().any(|s| s == "apibay"));
        assert!(t.iter().any(|s| s == "knaben"));

        let no_server = Config {
            jackett_url: String::new(),
            prowlarr_url: String::new(),
            ..Config::default()
        };
        let t = targets(&no_server);
        assert!(!t.iter().any(|s| s == "all"));

        let prowlarr = Config {
            jackett_url: String::new(),
            prowlarr_url: "http://localhost:9696".into(),
            ..Config::default()
        };
        assert!(targets(&prowlarr).iter().any(|s| s == "all"));

        // Sources the user switched off stay off for background polls too.
        let with_disabled = Config {
            disabled_indexers: vec!["apibay".into()],
            ..Config::default()
        };
        assert!(!targets(&with_disabled).iter().any(|s| s == "apibay"));
        assert!(targets(&with_disabled).iter().any(|s| s == "knaben"));
    }

    fn spawn_stub(responses: Vec<(u16, &'static str)>) -> (String, std::thread::JoinHandle<()>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let h = std::thread::spawn(move || {
            for (code, body) in responses {
                let Ok((mut s, _)) = l.accept() else { break };
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                let resp = format!(
                    "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        (format!("http://{addr}"), h)
    }

    #[test]
    fn fetch_watch_targets_reads_a_prowlarr_search_response() {
        let (base, h) = spawn_stub(vec![(
            200,
            r#"[{"title":"Dune 2021 1080p WEB-DL","indexer":"1337x","indexerId":7,
                  "size":2147483648,"seeders":12,"leechers":3,
                  "infoHash":"dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c",
                  "categories":[{"id":2000,"name":"Movies"}],"protocol":"torrent"}]"#,
        )]);
        let cfg = Config {
            prowlarr_url: base,
            prowlarr_key: "k".into(),
            timeout_secs: 5,
            ..Config::default()
        };
        let w = watch();
        let rows = fetch_watch_targets(&cfg, &w, &["all".to_string()]).unwrap();
        h.join().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Dune 2021 1080p WEB-DL");
        assert_eq!(rows[0].seeders, Some(12));
    }

    #[test]
    fn fetch_watch_errors_only_when_every_target_fails() {
        let (base, h) = spawn_stub(vec![(401, r#"{"error":"bad key"}"#)]);
        let cfg = Config {
            prowlarr_url: base,
            prowlarr_key: "wrong".into(),
            timeout_secs: 5,
            ..Config::default()
        };
        let err = fetch_watch_targets(&cfg, &watch(), &["all".to_string()]).unwrap_err();
        h.join().unwrap();
        assert!(!err.is_empty());
        assert!(!err.contains("wrong"), "the API key must not leak: {err}");
    }

    #[test]
    fn apply_watch_result_alerts_once_for_new_rows_only() {
        let mut w = watch();
        // Baseline poll: seeded, never an alert.
        let o = apply_watch_result(&mut w, vec![row("Old release 1080p", 10)]);
        assert!(o.seeded);
        assert_eq!(o.new_rows, 0);
        assert!(o.alert.is_none());

        // New row arrives -> one alert, with the query in the summary.
        let mut o = apply_watch_result(&mut w, vec![row("Fresh release 2160p", 9)]);
        assert!(!o.seeded);
        assert_eq!(o.new_rows, 1);
        let (summary, body) = o.alert.take().expect("new row must alert");
        assert!(summary.contains("probe") || summary.contains("dune"));
        assert!(summary.contains("1 new match"), "summary was {summary:?}");
        assert_eq!(body, "Fresh release 2160p");

        // Re-polling the same row is silent.
        let o = apply_watch_result(&mut w, vec![row("Fresh release 2160p", 9)]);
        assert_eq!(o.new_rows, 0);
        assert!(o.alert.is_none());
    }

    #[test]
    fn alert_text_truncates_long_titles_and_never_carries_a_key() {
        let long = format!("{} 1080p", "\u{1f3ac}".repeat(100));
        let mut r = row(&long, 5);
        r.magnet_uri = Some("magnet:?xt=urn:btih:abc&apikey=SECRETKEY".into());
        let (_, body) = alert_text("dune", &[r.clone(), row("second 720p", 1)]).unwrap();
        assert!(body.ends_with("\u{00b7}  +1 more"));
        assert!(body.chars().count() <= 80 + "  \u{00b7}  +1 more".chars().count());
        assert!(body.contains('\u{2026}'));
        assert!(
            !body.contains("SECRETKEY"),
            "body must come from the title only"
        );
        // Non-ASCII titles stay valid UTF-8 (truncated on a char boundary).
        assert!(body.starts_with("\u{1f3ac}"));
    }

    #[test]
    fn filter_summary_lists_only_active_filters() {
        assert_eq!(filter_summary(&FilterQuery::default()), "no filters");
        let q = FilterQuery {
            min_seed: 10,
            max_bytes: 4 * 1_073_741_824,
            min_year: 2020,
            tracker: "1337".into(),
            text: "dune".into(),
            health: Hlth::Good,
            res: Some(Res::Uhd),
            hdr: true,
            x265: true,
        };
        let s = filter_summary(&q);
        for needle in [
            "text", "dune", "10 seeds", "4 GB", "2020", "1337", "GOOD", "4K", "HDR", "x265",
        ] {
            assert!(s.contains(needle), "summary {s:?} missing {needle}");
        }
        let q = FilterQuery {
            max_bytes: 1_610_612_736, // 1.5 GiB
            ..FilterQuery::default()
        };
        assert_eq!(filter_summary(&q), "\u{2264} 1.50 GB");
    }

    #[test]
    fn due_in_follows_the_rss_backoff_curve() {
        use std::time::Duration;
        let interval = Duration::from_secs(600);
        assert_eq!(
            due_in(interval, 0, Duration::from_secs(100)),
            Duration::from_secs(500)
        );
        // One failure doubles the wait; two double again but refresh_delay
        // caps at 30 min (1800 s), so 2 and 3 failures share that cap.
        assert_eq!(
            due_in(interval, 1, Duration::from_secs(100)),
            Duration::from_secs(1100)
        );
        assert_eq!(
            due_in(interval, 2, Duration::from_secs(100)),
            Duration::from_secs(1700)
        );
        assert_eq!(
            due_in(interval, 3, Duration::from_secs(100)),
            Duration::from_secs(1700)
        );
        // Past the deadline: due now.
        assert!(due_in(interval, 0, Duration::from_secs(600)).is_zero());
        assert_eq!(due_in(Duration::ZERO, 0, Duration::ZERO), Duration::ZERO);
    }

    #[test]
    fn fetch_watch_tolerates_one_dead_target_when_another_answers() {
        // Two target attempts against the stub: the first fails (401, not
        // retryable), the second answers — the surviving rows must be kept.
        let (base, h) = spawn_stub(vec![
            (401, r#"{"error":"down"}"#),
            (
                200,
                r#"[{"title":"Kept row 1080p","indexer":"1337x","size":10,"seeders":1,"leechers":0,"categories":[{"id":2000,"name":"Movies"}],"infoHash":"dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c","protocol":"torrent"}]"#,
            ),
        ]);
        let cfg = Config {
            prowlarr_url: base,
            prowlarr_key: "k".into(),
            timeout_secs: 5,
            ..Config::default()
        };
        let rows =
            fetch_watch_targets(&cfg, &watch(), &["all".to_string(), "all".to_string()]).unwrap();
        h.join().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Kept row 1080p");
    }
}
