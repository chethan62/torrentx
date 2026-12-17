//! Minimal TorrServer HTTP client (github.com/YouROK/TorrServer REST API).
//!
//! Only used when `Config::torrserver_url` is set: TorrServer does the
//! BitTorrent I/O and caching, TorrentX adds the torrent, resolves the file
//! index, hands mpv/vlc the HTTP stream URL and stores the watch position in
//! TorrServer's `viewed` store. All calls are blocking and are made from
//! worker threads only — never the UI thread.

use crate::config::Config;
use crate::player::FileEntry;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(500);
const API_TIMEOUT: Duration = Duration::from_secs(10);

fn base(cfg: &Config) -> String {
    cfg.torrserver_url.trim().trim_end_matches('/').to_string()
}

/// Standard-alphabet base64 with padding. 20 lines vs a new dependency; used
/// only for the optional Basic auth header (the API key/password must never be
/// logged).
pub(crate) fn b64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            T[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// `Authorization: Basic …` for a TorrServer started with `-a`, or None when
/// no username is configured.
pub(crate) fn basic_header(user: &str, pass: &str) -> Option<String> {
    if user.is_empty() {
        return None;
    }
    Some(format!(
        "Authorization: Basic {}",
        b64(format!("{user}:{pass}").as_bytes())
    ))
}

fn post(cfg: &Config, path: &str, body: Value) -> Result<Value, String> {
    let url = format!("{}{}", base(cfg), path);
    let mut req = crate::jackett::shared_client()
        .post(&url)
        .json(&body)
        .timeout(API_TIMEOUT);
    if let Some(h) = basic_header(&cfg.torrserver_user, &cfg.torrserver_pass) {
        req = req.header("Authorization", h);
    }
    let resp = req
        .send()
        .map_err(|e| format!("TorrServer unreachable at {url}: {e}"))?;
    let status = resp.status();
    let text = resp.text().unwrap_or_default();
    if !status.is_success() {
        let msg = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| status.to_string());
        return Err(format!("TorrServer: {msg}"));
    }
    // `set`/`drop` answer 200 with an empty body.
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| format!("TorrServer answered {status} with non-JSON: {e}"))?;
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        return Err(format!("TorrServer: {err}"));
    }
    Ok(v)
}

/// Add a magnet and return its infohash (as TorrServer knows it).
pub(crate) fn add(cfg: &Config, magnet: &str) -> Result<String, String> {
    let v = post(cfg, "/torrents", json!({"action": "add", "link": magnet}))?;
    v.get("hash")
        .and_then(Value::as_str)
        .filter(|h| !h.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "TorrServer accepted the magnet but returned no hash".to_string())
}

/// Current status of a torrent on the server.
pub(crate) fn get(cfg: &Config, hash: &str) -> Result<Value, String> {
    post(cfg, "/torrents", json!({"action": "get", "hash": hash}))
}

/// Map `file_stats` to picker entries. Pure; tested against the real shape.
pub(crate) fn parse_files(v: &Value) -> Vec<FileEntry> {
    v.get("file_stats")
        .and_then(Value::as_array)
        .map(|files| {
            files
                .iter()
                .filter_map(|f| {
                    let length = f.get("length")?.as_u64()?;
                    Some(FileEntry {
                        idx: f.get("id")?.as_u64()? as usize,
                        name: f.get("path")?.as_str()?.to_string(),
                        size: crate::jackett::fmt_size(length),
                        bytes: length,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Wait up to `budget` for TorrServer to learn the torrent's metadata and
/// return its file list (1-based ids, as `/stream?index=` expects).
pub(crate) fn files(cfg: &Config, hash: &str, budget: Duration) -> Result<Vec<FileEntry>, String> {
    let deadline = Instant::now() + budget;
    loop {
        let v = get(cfg, hash)?;
        let files = parse_files(&v);
        if !files.is_empty() {
            return Ok(files);
        }
        if Instant::now() >= deadline {
            return Err("No metadata — the torrent's peers are unreachable".to_string());
        }
        std::thread::sleep(POLL);
    }
}

/// The URL the player opens. `index` is the TorrServer 1-based file id;
/// `playlist` asks for the M3U of every file (`&m3u`) starting at `index`.
pub(crate) fn stream_url(base: &str, magnet: &str, index: usize, playlist: bool) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(magnet.as_bytes()).collect();
    let tail = if playlist { "&m3u" } else { "&play" };
    format!(
        "{}/stream?link={encoded}&index={index}{tail}",
        base.trim_end_matches('/')
    )
}

/// One line for the detail pane while a TorrServer stream is active.
/// None when the status carries neither a state string nor peer counts.
pub(crate) fn format_stats(v: &Value) -> Option<String> {
    let stat = v.get("stat_string").and_then(Value::as_str).unwrap_or("");
    let peers = v.get("active_peers").and_then(Value::as_u64).unwrap_or(0);
    let seeders = v
        .get("connected_seeders")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if stat.is_empty() && peers == 0 && seeders == 0 {
        return None;
    }
    let mut parts = vec!["TorrServer".to_string()];
    if !stat.is_empty() {
        parts.push(stat.to_string());
    }
    parts.push(format!("{peers} peers ({seeders} seeders)"));
    Some(parts.join(" · "))
}

/// Best-effort: tell TorrServer to stop the torrent.
pub(crate) fn drop_torrent(cfg: &Config, hash: &str) {
    let _ = post(cfg, "/torrents", json!({"action": "drop", "hash": hash}));
}

/// One row of TorrServer's `viewed` store (playback position).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Viewed {
    pub(crate) hash: String,
    pub(crate) file_index: usize,
    pub(crate) timecode: f64,
}

pub(crate) fn parse_viewed(v: &Value) -> Vec<Viewed> {
    v.as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|r| {
                    Some(Viewed {
                        hash: r.get("hash")?.as_str()?.to_string(),
                        file_index: r.get("file_index")?.as_u64()? as usize,
                        timecode: r.get("timecode")?.as_f64()?,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Saved position for one file, or None (network/parse errors are silent —
/// resume is a convenience, never a precondition for playing).
pub(crate) fn viewed_position(cfg: &Config, hash: &str, file_index: usize) -> Option<f64> {
    let v = post(cfg, "/viewed", json!({"action": "list", "hash": hash})).ok()?;
    parse_viewed(&v)
        .into_iter()
        .find(|r| r.file_index == file_index)
        .map(|r| r.timecode)
}

/// Store a position in TorrServer (shared with other TorrServer clients).
pub(crate) fn viewed_set(cfg: &Config, hash: &str, file_index: usize, timecode: f64) {
    let _ = post(
        cfg,
        "/viewed",
        json!({"action": "set", "hash": hash, "file_index": file_index, "timecode": timecode}),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard_vectors() {
        assert_eq!(b64(b""), "");
        assert_eq!(b64(b"a"), "YQ==");
        assert_eq!(b64(b"ab"), "YWI=");
        assert_eq!(b64(b"abc"), "YWJj");
        assert_eq!(b64(b"user:pass"), "dXNlcjpwYXNz");
    }

    #[test]
    fn basic_header_is_only_when_a_user_is_configured() {
        assert_eq!(basic_header("", "secret"), None);
        assert_eq!(
            basic_header("user", "pass").as_deref(),
            Some("Authorization: Basic dXNlcjpwYXNz")
        );
    }

    #[test]
    fn parse_files_maps_torrentserver_file_stats() {
        // Real response body from POST /torrents {"action":"get",...} (MatriX.152).
        let v: Value = serde_json::from_str(
            r#"{
            "hash":"dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c","stat":3,
            "file_stats":[
                {"id":1,"path":"Big Buck Bunny/Big Buck Bunny.en.srt","length":140},
                {"id":2,"path":"Big Buck Bunny/Big Buck Bunny.mp4","length":276134947}
            ]}"#,
        )
        .unwrap();
        let f = parse_files(&v);
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].idx, 1);
        assert_eq!(f[0].bytes, 140);
        assert_eq!(f[1].idx, 2);
        assert_eq!(f[1].size, crate::jackett::fmt_size(276134947));
        assert!(parse_files(&serde_json::json!({"stat": 0})).is_empty());
    }

    #[test]
    fn stream_url_encodes_the_magnet_and_keeps_the_index() {
        let u = stream_url(
            "http://localhost:8090/",
            "magnet:?xt=urn:btih:abc&dn=a b&tr=udp%3A%2F%2Fx%3A1337",
            2,
            false,
        );
        assert!(u.starts_with("http://localhost:8090/stream?link="));
        assert!(u.ends_with("&index=2&play"));
        assert!(!u.contains("a b"));
        assert!(u.contains("dn%3Da+b")); // form_urlencoded space = '+'
        let p = stream_url("http://h:8090", "magnet:?xt=urn:btih:abc", 1, true);
        assert!(p.ends_with("&index=1&m3u"));
        assert!(!p.contains("&play"));
    }

    #[test]
    fn format_stats_summarises_a_real_status() {
        let v: Value = serde_json::from_str(
            r#"{"stat":3,"stat_string":"Torrent working","active_peers":3,"connected_seeders":3,"bytes_written":2588}"#,
        )
        .unwrap();
        assert_eq!(
            format_stats(&v).as_deref(),
            Some("TorrServer · Torrent working · 3 peers (3 seeders)")
        );
        assert!(format_stats(&serde_json::json!({})).is_none());
    }

    #[test]
    fn parse_viewed_reads_the_list_shape() {
        let v: Value = serde_json::from_str(
            r#"[{"hash":"abc","file_index":2,"timecode":1234.5},{"hash":"abc","file_index":1,"timecode":0}]"#,
        )
        .unwrap();
        let rows = parse_viewed(&v);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[0],
            Viewed {
                hash: "abc".into(),
                file_index: 2,
                timecode: 1234.5
            }
        );
        assert!(parse_viewed(&serde_json::json!({})).is_empty());
    }
}
