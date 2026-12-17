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

fn get(url: &str, key: &str, path: &str, timeout: u64) -> Result<String, String> {
    let ep = format!("{}{path}", base(url));
    let resp = shared_client()
        .get(&ep)
        .header("X-Api-Key", key)
        .timeout(Duration::from_secs(timeout))
        .send()
        .map_err(|e| format!("Prowlarr unreachable at {}: {e}", base(url)))?;
    let status = resp.status();
    let body = resp.text().unwrap_or_default();
    if !status.is_success() {
        let msg = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| status.to_string());
        return Err(format!("Prowlarr: {msg}"));
    }
    Ok(body)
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

/// Query string for `/api/v1/search`. `indexer` is Prowlarr's numeric id;
/// None searches every enabled torrent indexer.
fn search_path(query: &str, cat: &str, indexer: Option<u32>) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("query", query);
    q.append_pair("type", "search");
    if let Some(id) = indexer {
        q.append_pair("indexerIds", &id.to_string());
    }
    if let Some(id) = category_id(cat) {
        q.append_pair("categories", id);
    }
    format!("/api/v1/search?{}", q.finish())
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
                        .map(|c| c.name.as_str())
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
    let id = if idx.eq_ignore_ascii_case("all") {
        None
    } else {
        let ids = crate::lock_or_recover(&IDS);
        match ids.get(idx) {
            Some(id) => Some(*id),
            None => {
                return Err(format!(
                    "Prowlarr has no indexer named `{idx}` — refresh the indexer list"
                ));
            }
        }
    };
    let body = get(url, key, &search_path(query, cat, id), timeout)?;
    parse_search(&body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn search_url_encodes_and_keeps_the_category() {
        let u = search_path("the matrix", "Movies", Some(7));
        assert!(u.starts_with("/api/v1/search?"));
        assert!(u.contains("query=the+matrix"));
        assert!(u.contains("type=search"));
        assert!(u.contains("indexerIds=7"));
        assert!(u.contains("categories=2000"));
        assert!(!search_path("x", "All", None).contains("categories="));
    }

    #[test]
    fn parse_search_maps_torrent_releases_and_builds_a_magnet_from_the_hash() {
        let body = r#"[
          {"title":"Dune 2021 1080p WEB-DL","indexer":"1337x","indexerId":7,
           "size":2147483648,"seeders":12,"leechers":3,
           "publishDate":"2026-12-10T08:00:00Z","infoHash":"dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c",
           "categories":[{"id":2000,"name":"Movies"}],"protocol":"torrent"},
          {"title":"Usenet thing","indexer":"NZBgeek","size":1,"protocol":"usenet"}
        ]"#;
        let rows = parse_search(body).unwrap();
        assert_eq!(rows.len(), 1);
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
}
