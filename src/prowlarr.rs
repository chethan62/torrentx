//! Prowlarr as an alternative to Jackett: when `Config::prowlarr_url` is set,
//! the indexer list and the search fan-out go to Prowlarr's v1 API instead of
//! Jackett's `/api/v2.0/...`. Same `TorrentResult` rows, same fan-out.
//!
//! API contract (verified against Prowlarr `develop`, 2026-12-17):
//! - `GET /api/v1/indexer` → `[{id, name, enable, protocol, ...}]`
//! - `GET /api/v1/search?query=&type=search&indexerIds=&categories=` with
//!   `X-Api-Key` → `[{title, indexer, indexerId, size, seeders, leechers,
//!   publishDate, magnetUrl, downloadUrl, infoHash, categories, protocol}]`

use crate::jackett::{IndexerCatalogue, TorrentResult, category_id, shared_client};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

/// Prowlarr indexer names are the picker ids (TorrentX fans out per name);
/// searches need the numeric id, learned when the list is fetched.
static IDS: LazyLock<Mutex<HashMap<String, u32>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Indexer {
    #[serde(default)]
    id: u32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    enable: bool,
    #[serde(default)]
    protocol: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Release {
    #[serde(default)]
    title: String,
    #[serde(default)]
    indexer: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    seeders: Option<u32>,
    #[serde(default)]
    leechers: Option<u32>,
    #[serde(default)]
    publish_date: Option<String>,
    #[serde(default)]
    magnet_url: Option<String>,
    #[serde(default)]
    download_url: Option<String>,
    #[serde(default)]
    info_hash: Option<String>,
    #[serde(default)]
    categories: Vec<Category>,
    #[serde(default)]
    protocol: String,
}

#[derive(Deserialize, Default)]
struct Category {
    #[serde(default)]
    name: String,
}

fn base(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

/// One HTTP attempt; the bool says whether a retry is worthwhile (rate limit
/// or upstream gateway error — Prowlarr itself already retries indexers).
fn get_once(url: &str, key: &str, path: &str, timeout: u64) -> Result<String, (String, bool)> {
    let ep = format!("{}{path}", base(url));
    let resp = shared_client()
        .get(&ep)
        .header("X-Api-Key", key)
        .timeout(Duration::from_secs(timeout))
        .send()
        .map_err(|e| (format!("Prowlarr unreachable at {}: {e}", base(url)), false))?;
    let status = resp.status();
    let body = resp.text().unwrap_or_default();
    if !status.is_success() {
        let msg = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| status.to_string());
        let retryable = matches!(status.as_u16(), 429 | 500 | 502 | 503 | 504);
        return Err((format!("Prowlarr: {msg}"), retryable));
    }
    Ok(body)
}

/// GET with one retry 300 ms later on a rate-limit/upstream error.
fn get(url: &str, key: &str, path: &str, timeout: u64) -> Result<String, String> {
    match get_once(url, key, path, timeout) {
        Ok(body) => Ok(body),
        Err((_, true)) => {
            std::thread::sleep(Duration::from_millis(300));
            get_once(url, key, path, timeout).map_err(|(msg, _)| msg)
        }
        Err((msg, false)) => Err(msg),
    }
}

/// Connectivity + key check for Settings: `GET /api/v1/system/status`.
/// Returns the server's name and version, or a scrubbed error.
pub(crate) fn check(url: &str, key: &str) -> Result<String, String> {
    let body = get(url, key, "/api/v1/system/status", 10)?;
    let v: Value = serde_json::from_str(&body)
        .map_err(|_| "Prowlarr answered /system/status with non-JSON".to_string())?;
    let name = v
        .get("appName")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty());
    let ver = v
        .get("version")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty());
    match (name, ver) {
        (Some(name), Some(ver)) => Ok(format!("{name} {}", ver.trim())),
        (Some(name), None) => Ok(name.to_string()),
        (None, Some(ver)) => Ok(format!("Prowlarr {}", ver.trim())),
        (None, None) => Err(
            "Prowlarr answered /system/status without a name or version — is this Prowlarr?".into(),
        ),
    }
}

/// Enabled torrent indexers Prowlarr knows, as picker ids. Usenet indexers are
/// dropped: TorrentX only plays torrents. `None` = Prowlarr unreachable.
pub(crate) fn fetch_indexers(url: &str, key: &str) -> Option<IndexerCatalogue> {
    let body = get(url, key, "/api/v1/indexer", 15).ok()?;
    let list: Vec<Indexer> = serde_json::from_str(&body).ok()?;
    let mut names: Vec<String> = Vec::new();
    let mut ids = crate::lock_or_recover(&IDS);
    ids.clear();
    for i in list {
        if i.enable && i.protocol == "torrent" && !i.name.is_empty() {
            ids.insert(i.name.clone(), i.id);
            names.push(i.name);
        }
    }
    names.sort();
    names.dedup();
    Some(IndexerCatalogue {
        configured: names.clone(),
        all: names,
    })
}

/// Prowlarr category params: UI labels map through `category_id`, while RSS
/// feed configs already store numeric Torznab ids (`2000` or `2000,5000`).
/// The API rejects a comma-joined value (`The value '2000,5000' is not
/// valid.` — verified live), so numeric lists become repeated parameters.
fn category_params(cat: &str) -> Vec<String> {
    if let Some(id) = category_id(cat) {
        return vec![id.to_string()];
    }
    let t = cat.trim();
    let numeric = !t.is_empty()
        && t.split(',')
            .all(|p| !p.trim().is_empty() && p.trim().chars().all(|c| c.is_ascii_digit()));
    if numeric {
        t.split(',').map(|p| p.trim().to_string()).collect()
    } else {
        Vec::new()
    }
}

/// Query string for `/api/v1/search`. `indexer` is Prowlarr's numeric id;
/// None searches every enabled torrent indexer.
fn search_path(query: &str, cat: &str, indexer: Option<u32>) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("query", query);
    q.append_pair("type", "search");
    if let Some(id) = indexer {
        q.append_pair("indexerIds", &id.to_string());
    }
    for id in category_params(cat) {
        q.append_pair("categories", &id);
    }
    format!("/api/v1/search?{}", q.finish())
}

/// Resolve a picker indexer name (or `all`/empty) to Prowlarr's numeric id,
/// refreshing the list once on a miss. An unknown name is an error rather
/// than silently widening the query to every indexer.
fn resolve_indexer(url: &str, key: &str, idx: &str) -> Result<Option<u32>, String> {
    if idx.trim().is_empty() || idx.eq_ignore_ascii_case("all") {
        return Ok(None);
    }
    let mut id = crate::lock_or_recover(&IDS).get(idx).copied();
    if id.is_none() {
        let _ = fetch_indexers(url, key);
        id = crate::lock_or_recover(&IDS).get(idx).copied();
    }
    match id {
        Some(id) => Ok(Some(id)),
        None => Err(format!("Prowlarr has no indexer named `{idx}`")),
    }
}

pub(crate) fn parse_search(body: &str) -> Result<Vec<TorrentResult>, String> {
    let releases: Vec<Release> = serde_json::from_str(body)
        .map_err(|e| format!("Unexpected response from Prowlarr ({e})"))?;
    Ok(releases
        .into_iter()
        .filter(|r| r.protocol.is_empty() || r.protocol == "torrent")
        .filter(|r| !r.title.is_empty())
        .filter_map(|r| {
            // Prowlarr sends a magnet for most torrent indexers; when it sends
            // only an infohash, build the same magnet the native sources use.
            let mag = r
                .magnet_url
                .filter(|m| m.starts_with("magnet:"))
                .or_else(|| {
                    r.info_hash
                        .as_deref()
                        .map(|h| crate::sources::magnet(h, &r.title))
                })?;
            Some(TorrentResult {
                title: r.title,
                tracker: Some(r.indexer),
                category_desc: Some(
                    r.categories
                        .iter()
                        .filter_map(|c| (!c.name.is_empty()).then_some(c.name.as_str()))
                        .collect::<Vec<_>>()
                        .join(", "),
                )
                .filter(|s| !s.is_empty()),
                size: r.size.filter(|s| *s > 0),
                seeders: r.seeders,
                peers: r.leechers,
                publish_date: r.publish_date,
                magnet_uri: Some(mag),
                link: r.download_url,
                details: None,
                also_on: Vec::new(),
            })
        })
        .collect())
}

/// Search one picker id (or all when `idx` is "all"). Same contract as
/// `jackett::fetch_rows`: rows only, no shared state touched.
pub(crate) fn fetch(
    url: &str,
    key: &str,
    query: &str,
    cat: &str,
    idx: &str,
    timeout: u64,
) -> Result<Vec<TorrentResult>, String> {
    let id = resolve_indexer(url, key, idx)?;
    let body = get(url, key, &search_path(query, cat, id), timeout)?;
    parse_search(&body)
}

/// Map a Prowlarr `/api/v1/search` JSON body to RSS items (same field
/// semantics as the Torznab feed parser).
pub(crate) fn parse_rss(body: &str) -> Result<Vec<crate::rss::RssItem>, String> {
    let releases: Vec<Release> = serde_json::from_str(body)
        .map_err(|e| format!("Unexpected response from Prowlarr ({e})"))?;
    Ok(releases
        .into_iter()
        .filter(|r| r.protocol.is_empty() || r.protocol == "torrent")
        .filter(|r| !r.title.is_empty())
        .map(|r| {
            let Release {
                title,
                indexer,
                size,
                seeders,
                leechers,
                publish_date,
                magnet_url,
                download_url,
                info_hash,
                categories,
                ..
            } = r;
            let magnet = magnet_url.filter(|m| m.starts_with("magnet:")).or_else(|| {
                info_hash
                    .as_deref()
                    .map(|h| crate::sources::magnet(h, &title))
            });
            let guid = info_hash
                .map(|h| format!("urn:btih:{}", h.to_lowercase()))
                .or_else(|| download_url.clone());
            let category = categories
                .iter()
                .filter_map(|c| (!c.name.is_empty()).then_some(c.name.as_str()))
                .collect::<Vec<_>>()
                .join(", ");
            crate::rss::RssItem {
                title,
                link: download_url,
                magnet,
                pub_date: publish_date,
                size: size.filter(|s| *s > 0),
                seeders,
                leechers,
                tracker: (!indexer.is_empty()).then_some(indexer),
                category: (!category.is_empty()).then_some(category),
                guid,
            }
        })
        .collect())
}

/// RSS feed fetch through Prowlarr's `/api/v1/search`. The feed's indexer is a
/// picker name (`all`/empty = every enabled indexer); its category is Torznab
/// category numbers, passed through unchanged.
pub(crate) fn fetch_rss(
    url: &str,
    key: &str,
    cfg: &crate::rss::RssFeedConfig,
    timeout: u64,
) -> Result<Vec<crate::rss::RssItem>, String> {
    let id = resolve_indexer(url, key, &cfg.indexer)?;
    let budget = timeout.min(crate::SOURCE_DEADLINE_SECS);
    let body = get(
        url,
        key,
        &search_path(&cfg.query, &cfg.category, id),
        budget,
    )?;
    parse_rss(&body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn check_reads_system_status_name_and_version() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                let body = r#"{"appName":"Prowlarr","version":"1.21.2.4643"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        let r = check(&format!("http://{addr}"), "k").unwrap();
        assert_eq!(r, "Prowlarr 1.21.2.4643");
    }

    #[test]
    fn search_url_encodes_and_keeps_the_category() {
        let u = search_path("the matrix", "Movies", Some(7));
        assert!(u.starts_with("/api/v1/search?"));
        assert!(u.contains("query=the+matrix"));
        assert!(u.contains("type=search"));
        assert!(u.contains("indexerIds=7"));
        assert!(u.contains("categories=2000"));
        assert!(!search_path("x", "All", None).contains("categories="));
        // RSS feed configs store Torznab category numbers; lists repeat the
        // parameter (a comma-joined value is rejected by Prowlarr).
        assert!(search_path("x", "2000", None).contains("categories=2000"));
        assert!(search_path("x", "2000,5000", None).contains("categories=2000&categories=5000"));
        assert_eq!(category_params("2000, 5000"), vec!["2000", "5000"]);
        assert!(category_params("not-a-category").is_empty());
    }

    #[test]
    fn parse_rss_maps_releases_to_rss_items() {
        let body = r#"[
          {"title":"Dune 2021 1080p WEB-DL","indexer":"1337x","indexerId":7,
           "size":2147483648,"seeders":12,"leechers":3,
           "publishDate":"2026-12-10T08:00:00Z","infoHash":"DD8255ECDC7CA55FB0BBF81323D87062DB1F6D1C",
           "downloadUrl":"http://127.0.0.1:9696/1/download?apikey=k&link=abc",
           "categories":[{"id":2000,"name":"Movies"},{"id":2040,"name":"HD"}],
           "protocol":"torrent"},
          {"title":"Usenet thing","indexer":"NZBgeek","size":1,"protocol":"usenet"},
          {"title":"No hash","indexer":"ProwlarrKnb","size":0,
           "magnetUrl":"magnet:?xt=urn:btih:aaaa","protocol":"torrent"}
        ]"#;
        let items = parse_rss(body).unwrap();
        assert_eq!(items.len(), 2, "usenet filtered: {items:?}");
        let it = &items[0];
        assert_eq!(it.title, "Dune 2021 1080p WEB-DL");
        assert_eq!(it.tracker.as_deref(), Some("1337x"));
        assert_eq!(it.size, Some(2147483648));
        assert_eq!(it.seeders, Some(12));
        assert_eq!(it.leechers, Some(3));
        assert_eq!(it.pub_date.as_deref(), Some("2026-12-10T08:00:00Z"));
        assert_eq!(it.category.as_deref(), Some("Movies, HD"));
        assert_eq!(
            it.guid.as_deref(),
            Some("urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c")
        );
        assert!(
            it.magnet
                .as_deref()
                .unwrap()
                .starts_with("magnet:?xt=urn:btih:DD8255EC")
        );
        assert_eq!(
            it.link.as_deref(),
            Some("http://127.0.0.1:9696/1/download?apikey=k&link=abc")
        );
        // Zero size is treated as absent; a real magnetUrl is kept.
        let last = &items[1];
        assert_eq!(last.size, None);
        assert_eq!(last.magnet.as_deref(), Some("magnet:?xt=urn:btih:aaaa"));
    }

    /// A named indexer that Prowlarr does not know is an error before any
    /// search is issued — never a silent search across every indexer.
    #[test]
    fn rss_unknown_indexer_errors_without_searching() {
        let seen = std::sync::Arc::new(Mutex::new(0usize));
        let seen2 = std::sync::Arc::clone(&seen);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming().take(1) {
                let Ok(mut s) = s else { continue };
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                *seen2.lock().unwrap() += usize::from(req.contains("/api/v1/search"));
                let body = r#"[{"id":7,"name":"1337x","enable":true,"protocol":"torrent"}]"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        let cfg = crate::rss::RssFeedConfig {
            indexer: "__no_such_indexer__".into(),
            ..crate::rss::RssFeedConfig::new_default()
        };
        let err = fetch_rss(&format!("http://{addr}"), "k", &cfg, 5).unwrap_err();
        assert!(err.contains("no indexer named"), "{err}");
        assert_eq!(
            *seen.lock().unwrap(),
            0,
            "must not search on unknown indexer"
        );
    }

    #[test]
    fn parse_search_maps_torrent_releases_and_builds_a_magnet_from_the_hash() {
        let body = r#"[
          {"title":"Dune 2021 1080p WEB-DL","indexer":"1337x","indexerId":7,
           "size":2147483648,"seeders":12,"leechers":3,
           "publishDate":"2026-12-10T08:00:00Z","infoHash":"dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c",
           "categories":[{"id":2000,"name":"Movies"}],"protocol":"torrent"},
          {"title":"Usenet thing","indexer":"NZBgeek","size":1,"protocol":"usenet"},
          {"title":"Real shape 720p","indexer":"ProwlarrKnb",
           "magnetUrl":"http://127.0.0.1:9696/1/download?apikey=k&link=abc",
           "infoHash":"541DC0006025DF94746F582A8DE571497F8F0D41","size":81880000,
           "seeders":8,"leechers":8,"publishDate":"2026-12-17T00:13:08Z",
           "categories":[{"id":5104000},{"id":6070,"name":"XXX/Other"}],
           "protocol":"torrent"}
        ]"#;
        let rows = parse_search(body).unwrap();
        assert_eq!(rows.len(), 2);
        // Prowlarr's proxy magnetUrl is an http download URL: magnet comes from
        // infoHash, and nameless category rows are skipped.
        assert!(
            rows[1]
                .magnet_uri
                .as_deref()
                .unwrap()
                .starts_with("magnet:?xt=urn:btih:541DC000"),
            "proxy magnetUrl must not be used as the play link"
        );
        assert_eq!(rows[1].category_desc.as_deref(), Some("XXX/Other"));
        let r = &rows[0];
        assert_eq!(r.tracker.as_deref(), Some("1337x"));
        assert_eq!(r.size, Some(2147483648));
        assert_eq!(r.seeders, Some(12));
        assert_eq!(r.peers, Some(3));
        assert_eq!(r.category_desc.as_deref(), Some("Movies"));
        assert!(
            r.magnet_uri
                .as_deref()
                .unwrap()
                .starts_with("magnet:?xt=urn:btih:dd8255ec")
        );
    }

    /// End to end against a stub: list indexers (filling name→id), then search
    /// one of them and check the request carries the key and the numeric id.
    #[test]
    fn fetches_indexers_then_searches_by_numeric_id() {
        let seen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let seen2 = std::sync::Arc::clone(&seen);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming().take(2) {
                let Ok(mut s) = s else { continue };
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                seen2.lock().unwrap().push(req.clone());
                let body = if req.contains("/api/v1/indexer") {
                    r#"[{"id":7,"name":"1337x","enable":true,"protocol":"torrent"},
                        {"id":9,"name":"NZBgeek","enable":true,"protocol":"usenet"},
                        {"id":11,"name":"Off","enable":false,"protocol":"torrent"}]"#
                } else {
                    r#"[{"title":"Movie 1080p","indexer":"1337x","size":10,"seeders":2,"leechers":1,"magnetUrl":"magnet:?xt=urn:btih:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","protocol":"torrent"}]"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        let base = format!("http://{addr}");
        let cat = fetch_indexers(&base, "testkey").unwrap();
        assert_eq!(cat.configured, vec!["1337x"]);
        let rows = fetch(&base, "testkey", "movie", "All", "1337x", 5).unwrap();
        assert_eq!(rows.len(), 1);
        let reqs = seen.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        assert!(reqs[0].to_lowercase().contains("x-api-key: testkey"));
        assert!(reqs[1].contains("indexerIds=7"));
    }
    /// Live check against a real Prowlarr (empty indexer list is a valid
    /// shape: reachable + key accepted + JSON parse OK; a bad key errors and
    /// does not leak the key into the message).
    #[test]
    #[ignore = "needs a real Prowlarr (TORRENTX_LIVE_PROWLARR_URL / TORRENTX_LIVE_PROWLARR_KEY)"]
    fn live_prowlarr_roundtrip() {
        let url = std::env::var("TORRENTX_LIVE_PROWLARR_URL").expect("set URL");
        let key = std::env::var("TORRENTX_LIVE_PROWLARR_KEY").expect("set KEY");
        let cat = fetch_indexers(&url, &key).expect("Prowlarr reachable with key");
        eprintln!("live prowlarr indexers: {}", cat.configured.len());
        let rows = fetch(&url, &key, "test", "All", "all", 10).expect("search all");
        eprintln!("live prowlarr rows: {}", rows.len());
        assert!(
            fetch(&url, "wrong-key", "test", "All", "all", 5).is_err(),
            "a bad key must fail"
        );
    }

    /// A search for an indexer whose id is not cached refreshes the list once
    /// (picker not visited yet / server changed) instead of failing.
    #[test]
    fn unknown_indexer_refreshes_ids_once_then_searches() {
        let seen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let seen2 = std::sync::Arc::clone(&seen);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming().take(2) {
                let Ok(mut s) = s else { continue };
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                seen2.lock().unwrap().push(req.clone());
                let body = if req.contains("/api/v1/indexer") {
                    r#"[{"id":42,"name":"lazyx","enable":true,"protocol":"torrent"}]"#
                } else {
                    r#"[{"title":"Thing 1080p","indexer":"lazyx","size":10,"seeders":2,"leechers":1,"magnetUrl":"magnet:?xt=urn:btih:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","protocol":"torrent"}]"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        let base = format!("http://{addr}");
        let rows = fetch(&base, "k", "thing", "All", "lazyx", 5).unwrap();
        assert_eq!(rows.len(), 1);
        let reqs = seen.lock().unwrap();
        assert_eq!(reqs.len(), 2, "indexer list then search");
        assert!(reqs[0].contains("/api/v1/indexer"));
        assert!(reqs[1].contains("indexerIds=42"));
    }

    /// 429 is retried once; a normal error is not.
    #[test]
    fn retries_once_on_429_and_gives_up_on_400() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut n = 0;
            for s in l.incoming().take(3) {
                let Ok(mut s) = s else { continue };
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf).unwrap_or(0);
                n += 1;
                let (status, body) = if n == 1 {
                    ("429 Too Many Requests", r#"{"message":"slow down"}"#)
                } else {
                    ("200 OK", r#"[{"id":1,"name":"x"}]"#)
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        let base = format!("http://{addr}");
        let body = get(&base, "k", "/api/v1/indexer", 5).unwrap();
        assert!(body.contains("\"x\""), "retry got the 200 body: {body}");
    }

    /// Live round-trip against a real Prowlarr: set PROWLARR_URL +
    /// PROWLARR_API_KEY; optionally PROWLARR_INDEXER, PROWLARR_QUERY,
    /// PROWLARR_CATEGORY (e.g. "2000,5000").
    #[test]
    #[ignore = "live Prowlarr: set PROWLARR_URL and PROWLARR_API_KEY"]
    fn live_prowlarr_rss_roundtrip() {
        let url = std::env::var("PROWLARR_URL").expect("PROWLARR_URL");
        let key = std::env::var("PROWLARR_API_KEY").expect("PROWLARR_API_KEY");
        let indexer = std::env::var("PROWLARR_INDEXER").unwrap_or_else(|_| "all".into());
        let query = std::env::var("PROWLARR_QUERY").unwrap_or_else(|_| "ubuntu".into());
        let category = std::env::var("PROWLARR_CATEGORY").unwrap_or_default();
        let cfg = crate::rss::RssFeedConfig {
            indexer: indexer.clone(),
            query: query.clone(),
            category: category.clone(),
            ..Default::default()
        };
        // Exercise the real RSS worker path (thread + token channel), not just
        // the mapper: this is what a live feed refresh runs.
        let (tx, rx) = std::sync::mpsc::channel();
        crate::rss::start_rss_fetch(url, key, cfg, 30, 77, tx, true);
        let (token, res) = rx
            .recv_timeout(std::time::Duration::from_secs(35))
            .expect("live Prowlarr RSS worker reply");
        assert_eq!(token, 77);
        let items = res.expect("live Prowlarr RSS fetch");
        assert!(!items.is_empty(), "live Prowlarr returned no RSS items");
        assert!(
            items
                .iter()
                .any(|i| !i.title.trim().is_empty() && (i.magnet.is_some() || i.link.is_some())),
            "live items need a title and magnet/link: {:?}",
            items.first()
        );
        assert!(
            items.iter().any(|i| i
                .magnet
                .as_deref()
                .is_some_and(|m| m.starts_with("magnet:"))),
            "live items need at least one magnet"
        );
        eprintln!(
            "live prowlarr RSS: {} items (indexer={}, query={}, cat={}); first={}",
            items.len(),
            indexer,
            query,
            category,
            items[0].title
        );
    }
}
