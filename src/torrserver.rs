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

/// Value for the `Authorization` header of a TorrServer started with `-a`,
/// or None when no username is configured.
pub(crate) fn basic_header(user: &str, pass: &str) -> Option<String> {
    if user.is_empty() {
        return None;
    }
    let joined = [user, ":", pass].concat();
    let mut value = String::from("Basic ");
    value.push_str(&b64(joined.as_bytes()));
    Some(value)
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

/// `GET /echo` — connectivity + auth probe for Settings. TorrServer answers
/// with a plain-text build string (verified live: `MatriX.152`).
pub(crate) fn echo(cfg: &Config) -> Result<String, String> {
    let url = format!("{}/echo", base(cfg));
    let mut req = crate::jackett::shared_client()
        .get(&url)
        .timeout(Duration::from_secs(5));
    if let Some(h) = basic_header(&cfg.torrserver_user, &cfg.torrserver_pass) {
        req = req.header("Authorization", h);
    }
    let resp = req
        .send()
        .map_err(|e| format!("TorrServer unreachable at {url}: {e}"))?;
    let status = resp.status();
    let body = resp.text().unwrap_or_default();
    if !status.is_success() {
        return Err(format!("TorrServer answered {}", status.as_u16()));
    }
    let ver = echo_version(&body)
        .ok_or_else(|| "TorrServer answered /echo with an empty response".to_string())?;
    Ok(format!("TorrServer {ver}"))
}

/// First non-empty line of `/echo`, trimmed and bounded (never logs more than
/// the server's own build id if it returns HTML or an error page).
fn echo_version(body: &str) -> Option<String> {
    let first = body.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(first.chars().take(40).collect())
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
/// Note: TorrServer zeroes the timecode unless its own "Track timecode"
/// setting is on — verified live: set 123.5 came back 0.0. That is why
/// TorrentX keeps a local copy as well (see `save_position` / `position`).
pub(crate) fn viewed_set(cfg: &Config, hash: &str, file_index: usize, timecode: f64) {
    let _ = post(
        cfg,
        "/viewed",
        json!({"action": "set", "hash": hash, "file_index": file_index, "timecode": timecode}),
    );
}

fn positions_path() -> std::path::PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("torrentx")
        .join("positions.json")
}

fn parse_positions(body: &str) -> std::collections::HashMap<String, f64> {
    serde_json::from_str(body).unwrap_or_default()
}

fn local_position_at(path: &std::path::Path, key: &str) -> Option<f64> {
    let body = std::fs::read_to_string(path).ok()?;
    parse_positions(&body).get(key).copied()
}

fn local_set_at(path: &std::path::Path, key: &str, secs: f64) {
    let mut map = std::fs::read_to_string(path)
        .map(|b| parse_positions(&b))
        .unwrap_or_default();
    if secs < 1.0 {
        map.remove(key);
    } else {
        map.insert(key.to_string(), secs);
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = crate::unique_tmp(path);
    if let Ok(body) = serde_json::to_string(&map)
        && std::fs::write(&tmp, body).is_ok()
    {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// Last position for one file: the local TorrentX store first (always works),
/// then TorrServer's `viewed` store when it actually tracks timecodes (a
/// non-zero row means another client saved it).
pub(crate) fn position(cfg: &Config, hash: &str, file_index: usize) -> Option<f64> {
    let path = positions_path();
    let key = format!("{hash}:{file_index}");
    local_position_at(&path, &key)
        .filter(|t| *t >= 1.0)
        .or_else(|| viewed_position(cfg, hash, file_index).filter(|t| *t >= 1.0))
}

/// Save a position: locally for TorrentX's own resume, and to TorrServer's
/// `viewed` store for cross-device clients (no-op value there if the server
/// does not track timecodes).
pub(crate) fn save_position(cfg: &Config, hash: &str, file_index: usize, timecode: f64) {
    local_set_at(&positions_path(), &format!("{hash}:{file_index}"), timecode);
    viewed_set(cfg, hash, file_index, timecode);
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
            Some("Basic dXNlcjpwYXNz")
        );
    }

    #[test]
    fn echo_reports_a_torrserver_build_string_and_rejects_empty() {
        assert_eq!(echo_version("MatriX.152\n"), Some("MatriX.152".into()));
        assert_eq!(
            echo_version("  \n  MatriX.152  \nrest"),
            Some("MatriX.152".into())
        );
        assert_eq!(echo_version(""), None);
        assert_eq!(echo_version("   \n"), None);
        assert_eq!(echo_version(&"x".repeat(100)).unwrap().chars().count(), 40);
    }

    #[test]
    fn parse_files_maps_torrserver_file_stats() {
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

    /// Live round-trip against a real TorrServer (e.g. the user unit on :8090).
    /// No display needed (HTTP only).
    /// Run: TORRENTX_LIVE_TORRSERVER=http://127.0.0.1:8090 \
    ///      cargo test --lib live_torrserver -- --ignored --nocapture
    /// `position()` checks the local position store (server `/viewed` rows read
    /// back 0.0 when the server's Track timecode option is off).
    #[test]
    #[ignore = "needs a real TorrServer (TORRENTX_LIVE_TORRSERVER)"]
    fn live_torrserver_roundtrip() {
        let base = std::env::var("TORRENTX_LIVE_TORRSERVER").expect("set TORRENTX_LIVE_TORRSERVER");
        let cfg = Config {
            torrserver_url: base,
            torrserver_user: std::env::var("TORRENTX_LIVE_TORRSERVER_USER").unwrap_or_default(),
            torrserver_pass: std::env::var("TORRENTX_LIVE_TORRSERVER_PASS").unwrap_or_default(),
            ..Config::default()
        };
        // Big Buck Bunny: an active public swarm, so metadata resolves.
        let magnet =
            "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c&dn=Big+Buck+Bunny";
        let hash = add(&cfg, magnet).expect("add accepted");
        let files = files(&cfg, &hash, std::time::Duration::from_secs(60)).expect("file list");
        assert!(!files.is_empty());
        let idx = files.iter().max_by_key(|f| f.bytes).unwrap().idx;

        let url = stream_url(&cfg.torrserver_url, magnet, idx, false);
        let resp = crate::jackett::shared_client()
            .get(&url)
            .header("Range", "bytes=0-1023")
            .timeout(std::time::Duration::from_secs(30))
            .send()
            .expect("stream request");
        assert!(
            matches!(resp.status().as_u16(), 200 | 206),
            "stream status {}",
            resp.status()
        );

        // Resume: local store guarantees the value; TorrServer's viewed row
        // exists too but reads back 0.0 when Track timecode is off (live fact).
        save_position(&cfg, &hash, idx, 123.5);
        assert_eq!(position(&cfg, &hash, idx), Some(123.5));
        let st = get(&cfg, &hash).expect("status");
        assert!(format_stats(&st).is_some(), "stats line from {st}");
        drop_torrent(&cfg, &hash);
    }

    #[test]
    fn local_position_store_round_trips_and_drops_below_a_second() {
        let dir = std::env::temp_dir().join(format!("tx-pos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("positions.json");
        assert_eq!(local_position_at(&path, "h:1"), None);
        local_set_at(&path, "h:1", 123.5);
        local_set_at(&path, "h:2", 42.0);
        assert_eq!(local_position_at(&path, "h:1"), Some(123.5));
        assert_eq!(local_position_at(&path, "h:2"), Some(42.0));
        local_set_at(&path, "h:1", 0.0);
        assert_eq!(local_position_at(&path, "h:1"), None);
        assert_eq!(local_position_at(&path, "h:2"), Some(42.0));
        let _ = std::fs::remove_dir_all(&dir);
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
