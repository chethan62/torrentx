//! Send a magnet to a qBittorrent Web API (v2).
//!
//! `torrents/add` (`urls=<magnet>`) is the only call that matters; how it is
//! authenticated depends on what the client offers, in this order:
//!
//! 1. **API key** (qBittorrent 5.2+): `Authorization: Bearer ***, stateless —
//!    no login call, no cookie, and qBittorrent skips its CSRF check for it.
//! 2. **Localhost bypass** (`WebUI/LocalHostAuth=false`): the client already
//!    treats a local request as authenticated, so no header at all.
//! 3. **Login** (every version): `auth/login` with a form body, which must carry
//!    a `Referer` or qBittorrent answers 401 even with the right password, then
//!    echo back whatever `Set-Cookie` it returned.
//!
//! With no URL configured, the connection details come from the local client's
//! own `qBittorrent.conf` (see [`local`]) — the Web UI is off by default in GUI
//! builds and its password is a one-time random string, so asking the user to
//! type either is asking them to fail.
//!
//! Deliberately qBittorrent only: it is the client most Jackett users run, its
//! API is stable, and Transmission/Deluge speak different protocols that would
//! each need their own crate or JSON-RPC session handling.

use std::sync::Mutex;
use std::time::Duration;

use crate::config::Config;

/// `application/x-www-form-urlencoded` body. Nested magnets carry `&`, `?` and
/// `:` — hand-concatenating them would truncate the request at the first `&`.
fn form_body(pairs: &[(&str, &str)]) -> String {
    let mut ser = form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        ser.append_pair(k, v);
    }
    ser.finish()
}

/// What a local qBittorrent's own config says about its Web UI. Read-only:
/// TorrentX never writes another app's config (qBittorrent rewrites it on exit,
/// so an edit made while it runs would silently vanish anyway).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LocalQbt {
    pub port: u16,
    /// `WebUI/APIKey`, already format-checked (`qbt_` + 28 chars).
    pub api_key: Option<String>,
    /// `WebUI/LocalHostAuth`: `true` = auth required, `false` = localhost bypass.
    pub local_auth: bool,
    /// `WebUI/Enabled`: `false` by default in GUI builds, `true` for `-nox`.
    pub enabled: bool,
}

/// Config paths to try, in order: the Flatpak's own copy first, then the
/// native one. The Flatpak keeps its config under `~/.var/app/...` and is the
/// client most people actually run, so it wins when both exist.
///
/// ponytail: nothing observable distinguishes "which one is running" — both
/// default to port 8080 — so a user running the native build alongside a
/// Flatpak one sets `qbittorrent_url` explicitly.
fn conf_candidates() -> Vec<std::path::PathBuf> {
    let mut v = Vec::with_capacity(2);
    if let Some(h) = dirs::home_dir() {
        v.push(h.join(".var/app/org.qbittorrent.qBittorrent/config/qBittorrent/qBittorrent.conf"));
    }
    if let Some(d) = dirs::config_dir() {
        v.push(d.join("qBittorrent").join("qBittorrent.conf"));
    }
    v
}

/// Port of a localhost WebUI URL (`http://localhost:8080`, `127.0.0.1`), used
/// to match an explicit URL with the local client's config.
fn local_url_port(base: &str) -> Option<u16> {
    let rest = base
        .strip_prefix("http://localhost:")
        .or_else(|| base.strip_prefix("http://127.0.0.1:"))?;
    rest.split(['/', '?']).next()?.parse().ok()
}

/// `true` only the first time it is called in this process. The ambiguity
/// warning sits on the per-frame path, so it must not repeat.
fn first_time() -> bool {
    static WARNED: std::sync::Once = std::sync::Once::new();
    let mut first = false;
    WARNED.call_once(|| first = true);
    first
}

/// QSettings writes `WebUI/Port` as `[WebUI]` + `Port=`, so a bare `Port=` under
/// another section must not win. Only `[WebUI]` is read; `None` when the file has
/// no such section (i.e. it is not a qBittorrent config).
pub(crate) fn parse_local_conf(text: &str) -> Option<LocalQbt> {
    let (mut section, mut saw) = (String::new(), false);
    let (mut port, mut api_key, mut local_auth, mut enabled) = (8080u16, None, true, false);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim().to_string();
            continue;
        }
        if section != "WebUI" {
            continue;
        }
        saw = true;
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim();
        match k.trim() {
            "Port" => port = v.parse().unwrap_or(8080),
            // Utils::APIKey::isValid: prefix "qbt_" + 28 chars. A hand-edited
            // junk value must fall through to login, not 401 the add.
            "APIKey" => {
                api_key = Some(v.to_string()).filter(|k| k.starts_with("qbt_") && k.len() == 32)
            }
            "LocalHostAuth" => local_auth = !v.eq_ignore_ascii_case("false"),
            "Enabled" => enabled = v.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }
    saw.then_some(LocalQbt {
        port,
        api_key,
        local_auth,
        enabled,
    })
}

/// All valid local WebUI configs, in candidate order (Flatpak, then native).
///
/// A fresh Flatpak config can exist with no `[WebUI]` section and is skipped
/// when another config parses. Cached on the candidates' mtimes: [`Qbt::from_cfg`]
/// runs every frame from the detail panel, and the user may enable the Web UI
/// while TorrentX is open.
fn local_candidates(warn: bool) -> Vec<LocalQbt> {
    static CACHE: Mutex<Option<(u64, Vec<LocalQbt>)>> = Mutex::new(None);
    let found: Vec<_> = conf_candidates()
        .into_iter()
        .filter(|p| p.is_file())
        .collect();
    let mut stamp = found.len() as u64;
    for p in &found {
        let m = std::fs::metadata(p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        stamp = stamp.wrapping_mul(1_000_003).wrapping_add(m);
    }
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((st, hit)) = cache.as_ref()
        && *st == stamp
    {
        return hit.clone();
    }
    let mut valid: Vec<(std::path::PathBuf, LocalQbt)> = Vec::new();
    for p in found {
        if let Some(l) = std::fs::read_to_string(&p)
            .ok()
            .and_then(|t| parse_local_conf(&t))
        {
            valid.push((p, l));
        }
    }
    if warn
        && let Some((c, _)) = valid.first()
        && valid.len() > 1
        && first_time()
    {
        let also: Vec<String> = valid
            .iter()
            .skip(1)
            .map(|(p, _)| p.display().to_string())
            .collect();
        eprintln!(
            "torrentx: two qBittorrent configs found; using {}, ignoring {} — set qbittorrent_url to choose",
            c.display(),
            also.join(", ")
        );
    }
    let hit: Vec<LocalQbt> = valid.into_iter().map(|(_, l)| l).collect();
    *cache = Some((stamp, hit.clone()));
    hit
}

fn local_with_warn(warn: bool) -> Option<LocalQbt> {
    local_candidates(warn).into_iter().next()
}

pub(crate) fn local() -> Option<LocalQbt> {
    local_with_warn(true)
}

/// For an explicit localhost URL, prefer the local config for that port that
/// carries an API key (the native config) over a bare localhost bypass.
fn local_for_url(base: &str) -> Option<LocalQbt> {
    let port = local_url_port(base)?;
    let matching: Vec<LocalQbt> = local_candidates(false)
        .into_iter()
        .filter(|l| l.enabled && l.port == port)
        .collect();
    matching
        .iter()
        .find(|l| l.api_key.is_some())
        .cloned()
        .or_else(|| matching.into_iter().next())
}

/// Why there is no client to send to. Shown when the row action is clicked with
/// nothing configured — "unreachable" is the wrong story for both cases.
pub(crate) fn not_configured_hint() -> String {
    match local() {
        Some(l) if !l.enabled => {
            "qBittorrent's Web UI is off — Tools → Options → Web UI → enable it".to_string()
        }
        Some(_) => "Set a qBittorrent URL in Settings first".to_string(),
        None => "qBittorrent not found — start it once, then enable Tools → Options → Web UI"
            .to_string(),
    }
}

/// Settings connection test: use the configured URL or the detected local
/// client, whichever `from_cfg` resolves.
pub(crate) fn check(cfg: &Config) -> Result<String, String> {
    let q = Qbt::from_cfg(cfg).ok_or_else(not_configured_hint)?;
    q.check()
}

/// Connection settings: the config's URL when set, otherwise the detected local
/// client. The API key is held in memory only — never written to `config.json`,
/// never logged.
#[derive(Clone)]
pub(crate) struct Qbt {
    base: String,
    user: String,
    pass: String,
    api_key: Option<String>,
    local_auth: bool,
}

/// One row from qBittorrent's `/api/v2/torrents/info`.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct QbtTorrent {
    pub hash: String,
    pub name: String,
    pub size: u64,
    /// 0.0..=1.0
    pub progress: f64,
    pub state: String,
    pub dlspeed: u64,
    pub upspeed: u64,
    /// Seconds, or qBittorrent's 8640000 sentinel for "infinity".
    pub eta: i64,
}

impl Qbt {
    /// `None` when there is nothing to send to, i.e. the feature is off.
    pub(crate) fn from_cfg(cfg: &Config) -> Option<Qbt> {
        // An explicit URL still reads a matching local config for its WebUI API
        // key / localhost bypass (e.g. native qBittorrent selected via URL),
        // but quietly: the URL already picked the instance.
        if !cfg.qbittorrent_url.trim().is_empty() {
            return Self::from_cfg_with(cfg, local_for_url(cfg.qbittorrent_url.trim()));
        }
        Self::from_cfg_with(cfg, local())
    }

    /// Split from [`Qbt::from_cfg`] so the detection branch is testable without a
    /// real `~/.config/qBittorrent` on the machine running the tests.
    fn from_cfg_with(cfg: &Config, local: Option<LocalQbt>) -> Option<Qbt> {
        let base = cfg.qbittorrent_url.trim().trim_end_matches('/').to_string();
        if !base.is_empty() {
            // Only borrow the local key/bypass when the URL points at that same
            // localhost port — never send a local key to a remote host.
            let own = local.filter(|l| l.enabled && local_url_port(&base) == Some(l.port));
            return Some(Qbt {
                base,
                user: cfg.qbittorrent_user.clone(),
                pass: cfg.qbittorrent_pass.clone(),
                api_key: own.as_ref().and_then(|l| l.api_key.clone()),
                local_auth: own.map(|l| l.local_auth).unwrap_or(true),
            });
        }
        // A detected client whose Web UI is off cannot be used; `not_configured_hint`
        // is what explains that on click.
        let l = local.filter(|l| l.enabled)?;
        Some(Qbt {
            base: format!("http://localhost:{}", l.port),
            user: cfg.qbittorrent_user.clone(),
            pass: cfg.qbittorrent_pass.clone(),
            api_key: l.api_key,
            local_auth: l.local_auth,
        })
    }

    /// Log in and return the `name=value` session cookie.
    fn login(&self, client: &reqwest::blocking::Client) -> Result<String, String> {
        let login = client
            .post(format!("{}/api/v2/auth/login", self.base))
            .header("Referer", &self.base)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(form_body(&[
                ("username", &self.user),
                ("password", &self.pass),
            ]))
            .send()
            .map_err(|e| format!("qBittorrent unreachable at {}: {e}", self.base))?;
        let status = login.status();
        // Take whatever cookie the login set, not a name we guessed: qBittorrent
        // 4.x calls it `SID`, 5.x `QBT_SID_<port>`. The whole `name=value` pair
        // goes back verbatim. Read it before `text()` consumes the response, but
        // do not *require* it yet: a wrong password answers `Fails.` with no
        // cookie, and "did not return a session cookie" would blame the protocol
        // for a bad password.
        let session = login
            .headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .filter_map(|c| c.split(';').next())
            .map(str::trim)
            .find(|c| !c.is_empty())
            .map(str::to_string);
        let body = login.text().unwrap_or_default();
        // 4.x answers 200 + "Ok."; 5.x answers 204 with no body. "Fails." is the
        // wrong-password answer in both, always with 200.
        let trimmed = body.trim();
        let logged_in =
            status.is_success() && (trimmed.is_empty() || trimmed.eq_ignore_ascii_case("ok."));
        if !logged_in {
            // qBittorrent answers 200 + "Fails." for a wrong password, and 403
            // when the client is banned for failed logins.
            return Err(if status == reqwest::StatusCode::FORBIDDEN {
                "qBittorrent refused the login (too many attempts — restart it)".to_string()
            } else {
                "qBittorrent login failed (check the user and password)".to_string()
            });
        }
        session.ok_or_else(|| "qBittorrent did not return a session cookie".to_string())
    }

    /// Pause (stop) one torrent; older qBittorrent uses `/pause`.
    pub(crate) fn pause(&self, hash: &str) -> Result<(), String> {
        self.torrent_action("stop", "pause", hash)
    }

    /// Resume (start) one torrent; older qBittorrent uses `/resume`.
    pub(crate) fn resume(&self, hash: &str) -> Result<(), String> {
        self.torrent_action("start", "resume", hash)
    }

    /// Remove one torrent from qBittorrent; `delete_files` also deletes its data.
    pub(crate) fn remove_torrent(&self, hash: &str, delete_files: bool) -> Result<(), String> {
        let client = crate::client_builder()
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| format!("qBittorrent client: {e}"))?;
        let req = client
            .post(format!("{}/api/v2/torrents/delete", self.base))
            .header("Referer", &self.base)
            .header("Content-Type", "application/x-www-form-urlencoded");
        let req = match (&self.api_key, self.local_auth) {
            (Some(key), _) => req.header("Authorization", format!("Bearer {key}")),
            (None, false) => req,
            (None, true) => req.header("Cookie", self.login(&client)?),
        };
        let resp = req
            .body(form_body(&[
                ("hashes", hash),
                ("deleteFiles", if delete_files { "true" } else { "false" }),
            ]))
            .send()
            .map_err(|e| format!("qBittorrent unreachable at {}: {e}", self.base))?;
        let st = resp.status();
        if st.is_success() {
            Ok(())
        } else {
            let body: String = resp
                .text()
                .unwrap_or_default()
                .trim()
                .chars()
                .take(120)
                .collect();
            Err(format!(
                "qBittorrent remove failed ({} {body})",
                st.as_u16()
            ))
        }
    }

    fn torrent_action(&self, primary: &str, legacy: &str, hash: &str) -> Result<(), String> {
        let client = crate::client_builder()
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| format!("qBittorrent client: {e}"))?;
        let cookie = if self.api_key.is_none() && self.local_auth {
            Some(self.login(&client)?)
        } else {
            None
        };
        for (i, ep) in [primary, legacy].into_iter().enumerate() {
            let req = client
                .post(format!("{}/api/v2/torrents/{ep}", self.base))
                .header("Referer", &self.base)
                .header("Content-Type", "application/x-www-form-urlencoded");
            let req = if let Some(key) = &self.api_key {
                req.header("Authorization", format!("Bearer {key}"))
            } else if let Some(c) = &cookie {
                req.header("Cookie", c)
            } else {
                req
            };
            let resp = req
                .body(form_body(&[("hashes", hash)]))
                .send()
                .map_err(|e| format!("qBittorrent unreachable at {}: {e}", self.base))?;
            let st = resp.status();
            if st.is_success() {
                return Ok(());
            }
            let body: String = resp
                .text()
                .unwrap_or_default()
                .trim()
                .chars()
                .take(120)
                .collect();
            if i == 0 && st == reqwest::StatusCode::NOT_FOUND {
                continue;
            }
            return Err(format!(
                "qBittorrent {primary} failed ({} {body})",
                st.as_u16()
            ));
        }
        Err(format!(
            "qBittorrent {primary} is not supported by this server"
        ))
    }

    /// Read the live torrent list from qBittorrent.
    pub(crate) fn torrents(&self) -> Result<Vec<QbtTorrent>, String> {
        let client = crate::client_builder()
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| format!("qBittorrent client: {e}"))?;
        let get = client
            .get(format!("{}/api/v2/torrents/info", self.base))
            .header("Referer", &self.base);
        let get = match (&self.api_key, self.local_auth) {
            (Some(key), _) => get.header("Authorization", format!("Bearer {key}")),
            (None, false) => get,
            (None, true) => get.header("Cookie", self.login(&client)?),
        };
        let resp = get
            .send()
            .map_err(|e| format!("qBittorrent unreachable at {}: {e}", self.base))?;
        let st = resp.status();
        let body = resp.text().unwrap_or_default();
        if !st.is_success() {
            let msg: String = body.trim().chars().take(160).collect();
            return Err(format!(
                "qBittorrent torrent list answered {} {}",
                st.as_u16(),
                msg
            ));
        }
        serde_json::from_str::<Vec<QbtTorrent>>(&body)
            .map_err(|e| format!("qBittorrent returned an unreadable torrent list: {e}"))
    }

    /// Connectivity + auth check for Settings: `GET /api/v2/app/version`.
    pub(crate) fn check(&self) -> Result<String, String> {
        let client = crate::client_builder()
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| format!("qBittorrent client: {e}"))?;
        let get = client
            .get(format!("{}/api/v2/app/version", self.base))
            .header("Referer", &self.base);
        let get = match (&self.api_key, self.local_auth) {
            (Some(key), _) => get.header("Authorization", format!("Bearer {key}")),
            (None, false) => get,
            (None, true) => get.header("Cookie", self.login(&client)?),
        };
        let resp = get
            .send()
            .map_err(|e| format!("qBittorrent unreachable at {}: {e}", self.base))?;
        let st = resp.status();
        let body = resp.text().unwrap_or_default();
        let ver = body.trim();
        if st.is_success() && !ver.is_empty() {
            Ok(format!(
                "qBittorrent {}",
                ver.chars().take(30).collect::<String>()
            ))
        } else {
            Err(format!(
                "qBittorrent answered {} {}",
                st.as_u16(),
                body.trim()
            ))
        }
    }

    /// Hand the magnet to the client, authenticating however it allows.
    pub(crate) fn add_magnet(&self, magnet: &str) -> Result<(), String> {
        // The session cookie is threaded by hand: reqwest's cookie store is a
        // non-default feature, and one `SID` value is the whole protocol.
        let client = crate::client_builder()
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| format!("qBittorrent client: {e}"))?;

        let add = client
            .post(format!("{}/api/v2/torrents/add", self.base))
            .header("Referer", &self.base)
            .header("Content-Type", "application/x-www-form-urlencoded");
        let add = match (&self.api_key, self.local_auth) {
            (Some(key), _) => add.header("Authorization", format!("Bearer {key}")),
            // Localhost bypass: the client already treats us as authenticated.
            (None, false) => add,
            (None, true) => add.header("Cookie", self.login(&client)?),
        };

        let resp = add
            .body(form_body(&[("urls", magnet)]))
            .send()
            .map_err(|e| format!("qBittorrent add failed: {e}"))?;
        let st = resp.status();
        let msg = resp.text().unwrap_or_default();
        // 200 is success; a 415 means the magnet was rejected as not a torrent.
        if st.is_success() || st == reqwest::StatusCode::UNSUPPORTED_MEDIA_TYPE {
            Ok(())
        } else {
            Err(format!("qBittorrent rejected the magnet ({st} {msg})"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Minimal HTTP mock: answers the login with `Ok.` + a cookie, records every
    /// request (line, headers, body) so the test can assert what was sent.
    pub(super) fn mock(
        reply_login: &'static str,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        mock_with(reply_login, true)
    }

    /// `cookie: false` reproduces qBittorrent's real wrong-password answer — 200
    /// + `Fails.` and **no** `Set-Cookie` — which the cookie-always mock hides.
    pub(super) fn mock_with(
        reply_login: &'static str,
        cookie: bool,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut s = stream.unwrap();
                let mut buf = Vec::new();
                let mut chunk = [0u8; 1024];
                // Read headers, then exactly Content-Length more bytes.
                loop {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(hdr_end) = text.find("\r\n\r\n") {
                        let len: usize = text
                            .lines()
                            .find_map(|l| {
                                l.strip_prefix("content-length: ")
                                    .or_else(|| l.strip_prefix("Content-Length: "))
                            })
                            .and_then(|v| v.trim().parse().ok())
                            .unwrap_or(0);
                        if buf.len() >= hdr_end + 4 + len {
                            break;
                        }
                    }
                }
                let req = String::from_utf8_lossy(&buf).to_string();
                let login = req.starts_with("POST /api/v2/auth/login");
                log.lock().unwrap().push(req);
                let body = if login { reply_login } else { "Ok." };
                let cookie = if login && cookie {
                    "set-cookie: SID=abc123; path=/\r\n"
                } else {
                    ""
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\ncontent-type: text/plain\r\n{cookie}connection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        (format!("http://127.0.0.1:{port}"), seen)
    }

    fn qbt(base: String) -> Qbt {
        Qbt {
            base,
            user: "admin".into(),
            pass: "secret".into(),
            api_key: None,
            local_auth: true,
        }
    }

    /// One-shot HTTP mock answering `/api/v2/torrents/info` with `body`.
    fn mock_torrents(
        body: &'static str,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            while !String::from_utf8_lossy(&buf).contains("\r\n\r\n") {
                let n = s.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            log.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buf).to_string());
            let resp = format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes());
        });
        (format!("http://127.0.0.1:{port}"), seen)
    }

    #[test]
    fn torrents_reads_the_list_with_bearer_auth() {
        let body = r#"[{"hash":"abc","name":"Example","size":1024,"progress":0.5,
            "state":"downloading","dlspeed":2048,"upspeed":512,"eta":90}]"#;
        let (base, seen) = mock_torrents(body);
        let mut q = qbt(base);
        q.api_key = Some("qbt_0123456789abcdefghijklmnopqr".into());
        q.local_auth = true;
        let list = q.torrents().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Example");
        assert_eq!(list[0].size, 1024);
        assert_eq!(list[0].state, "downloading");
        assert!((list[0].progress - 0.5).abs() < 1e-9);
        let reqs = seen.lock().unwrap().clone();
        assert!(
            reqs[0].starts_with("GET /api/v2/torrents/info"),
            "{}",
            reqs[0]
        );
        assert!(
            reqs[0]
                .to_ascii_lowercase()
                .contains("authorization: bearer "),
            "{}",
            reqs[0]
        );
    }

    #[test]
    fn pause_and_resume_post_stop_and_start_with_hash() {
        let (base, seen) = mock("Ok.");
        let mut q = qbt(base);
        q.api_key = Some("qbt_0123456789abcdefghijklmnopqr".into());
        q.pause("abc123").unwrap();
        q.resume("abc123").unwrap();
        let reqs = seen.lock().unwrap().clone();
        assert_eq!(reqs.len(), 2, "{reqs:?}");
        assert!(
            reqs[0].starts_with("POST /api/v2/torrents/stop"),
            "{}",
            reqs[0]
        );
        assert!(reqs[0].contains("hashes=abc123"), "{}", reqs[0]);
        assert!(
            reqs[1].starts_with("POST /api/v2/torrents/start"),
            "{}",
            reqs[1]
        );
        assert!(reqs[1].contains("hashes=abc123"), "{}", reqs[1]);
    }

    #[test]
    fn remove_posts_delete_without_deleting_files_by_default() {
        let (base, seen) = mock("Ok.");
        let mut q = qbt(base);
        q.api_key = Some("qbt_0123456789abcdefghijklmnopqr".into());
        q.remove_torrent("abc123", false).unwrap();
        let reqs = seen.lock().unwrap().clone();
        assert_eq!(reqs.len(), 1, "{reqs:?}");
        assert!(
            reqs[0].starts_with("POST /api/v2/torrents/delete"),
            "{}",
            reqs[0]
        );
        assert!(reqs[0].contains("hashes=abc123"), "{}", reqs[0]);
        assert!(reqs[0].contains("deleteFiles=false"), "{}", reqs[0]);
    }

    #[test]
    fn remove_with_delete_files_sets_delete_files_true() {
        let (base, seen) = mock("Ok.");
        let mut q = qbt(base);
        q.api_key = Some("qbt_0123456789abcdefghijklmnopqr".into());
        q.remove_torrent("abc123", true).unwrap();
        let reqs = seen.lock().unwrap().clone();
        assert_eq!(reqs.len(), 1, "{reqs:?}");
        assert!(
            reqs[0].starts_with("POST /api/v2/torrents/delete"),
            "{}",
            reqs[0]
        );
        assert!(reqs[0].contains("hashes=abc123"), "{}", reqs[0]);
        assert!(reqs[0].contains("deleteFiles=true"), "{}", reqs[0]);
    }

    #[test]
    fn torrents_reports_unreadable_json() {
        let (base, _) = mock_torrents("not json");
        let mut q = qbt(base);
        q.api_key = Some("qbt_0123456789abcdefghijklmnopqr".into());
        let err = q.torrents().unwrap_err();
        assert!(err.contains("unreadable torrent list"), "{err}");
    }

    #[test]
    fn login_then_add_sends_the_magnet_with_the_session_cookie() {
        let (base, seen) = mock("Ok.");
        qbt(base)
            .add_magnet("magnet:?xt=urn:btih:abc&dn=x")
            .unwrap();
        let reqs = seen.lock().unwrap().clone();
        assert_eq!(reqs.len(), 2, "one login, one add: {reqs:?}");
        assert!(reqs[0].contains("username=admin"), "{}", reqs[0]);
        assert!(reqs[0].contains("password=secret"), "{}", reqs[0]);
        assert!(reqs[0].contains("referer: http://127.0.0.1"), "{}", reqs[0]);
        assert!(
            reqs[1].starts_with("POST /api/v2/torrents/add"),
            "{}",
            reqs[1]
        );
        assert!(
            reqs[1].contains("urls=magnet%3A%3Fxt%3Durn%3Abtih%3Aabc%26dn%3Dx"),
            "the magnet must be form-encoded in the body: {}",
            reqs[1]
        );
        assert!(
            reqs[1].contains("cookie: SID=abc123"),
            "the add call must carry the session cookie: {}",
            reqs[1]
        );
    }

    #[test]
    fn a_wrong_password_is_reported_not_swallowed() {
        let (base, seen) = mock("Fails.");
        let err = qbt(base).add_magnet("magnet:?xt=urn:btih:abc").unwrap_err();
        assert!(err.contains("login failed"), "{err}");
        assert_eq!(seen.lock().unwrap().len(), 1, "no add after a failed login");
    }

    /// The real wrong-password answer is `200 Fails.` with **no** `Set-Cookie`.
    /// The error must name the password, not blame the protocol for a missing
    /// cookie — the cookie-always mock above cannot see this.
    #[test]
    fn a_wrong_password_without_a_cookie_still_names_the_password() {
        let (base, seen) = mock_with("Fails.", false);
        let err = qbt(base).add_magnet("magnet:?xt=urn:btih:abc").unwrap_err();
        assert!(err.contains("login failed"), "{err}");
        assert!(!err.contains("session cookie"), "{err}");
        assert_eq!(seen.lock().unwrap().len(), 1, "no add after a failed login");
    }

    /// The production path: nothing configured, so the client comes from
    /// detection. Proves the detected config is *usable*, not merely parseable —
    /// the parse is unit-tested, and `local_detection_reads_the_real_config`
    /// only checks the fields.
    ///
    /// ```text
    /// XDG_CONFIG_HOME=$HOME/.config cargo test --lib \
    ///   qbittorrent::tests::a_detected_client -- --ignored
    /// ```
    ///
    /// It adds a torrent with a dummy hash, so delete `torrentx-live-test`
    /// afterwards.
    #[test]
    #[ignore = "needs a running qBittorrent that the local config points at"]
    fn a_detected_client_accepts_the_magnet() {
        let cfg = Config::default();
        assert!(
            cfg.qbittorrent_url.trim().is_empty(),
            "this test is about detection, not a configured URL"
        );
        let q = Qbt::from_cfg(&cfg).expect("no local qBittorrent detected");
        q.add_magnet(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=torrentx-live-test",
        )
        .expect("the detected client should accept the magnet");
    }

    /// Live check against a real qBittorrent (the mock above proves the request
    /// shape; this proves qBittorrent accepts it). Ignored by default.
    ///
    /// Two auth routes, because both ship: an API key (5.2+, one Bearer
    /// request, no login) or user/password (login cookie). The key route is the
    /// one that works on a box where the Web UI password is only stored as a
    /// PBKDF2 hash.
    ///
    /// ```text
    /// TX_QBT_URL=http://localhost:8080 TX_QBT_LOCAL=1 \
    ///   cargo test --lib qbittorrent -- --ignored
    /// TX_QBT_URL=http://localhost:8080 TX_QBT_API_KEY=qbt_… \
    ///   cargo test --lib qbittorrent -- --ignored
    /// TX_QBT_URL=http://localhost:8080 TX_QBT_USER=admin TX_QBT_PASS=… \
    ///   cargo test --lib qbittorrent -- --ignored
    /// ```
    ///
    /// It adds a torrent with a dummy hash, so delete `torrentx-live-test`
    /// afterwards.
    #[test]
    #[ignore = "needs a running qBittorrent; set TX_QBT_URL plus TX_QBT_LOCAL=1, TX_QBT_API_KEY, or TX_QBT_USER/TX_QBT_PASS"]
    fn a_real_webui_accepts_the_magnet() {
        let Ok(url) = std::env::var("TX_QBT_URL") else {
            panic!(
                "set TX_QBT_URL, plus TX_QBT_LOCAL=1, TX_QBT_API_KEY, or TX_QBT_USER + TX_QBT_PASS"
            );
        };
        let q = match (
            std::env::var("TX_QBT_LOCAL").is_ok(),
            std::env::var("TX_QBT_API_KEY"),
        ) {
            // Localhost bypass: the client already treats us as authenticated.
            // This is the mode a default Flatpak install runs in, and the only
            // one that works when the Web UI has neither a password nor a key.
            (true, _) => Qbt {
                base: url,
                user: String::new(),
                pass: String::new(),
                api_key: None,
                local_auth: false,
            },
            (false, Ok(key)) => Qbt {
                base: url,
                user: String::new(),
                pass: String::new(),
                api_key: Some(key),
                local_auth: false,
            },
            (false, Err(_)) => {
                let (Ok(user), Ok(pass)) =
                    (std::env::var("TX_QBT_USER"), std::env::var("TX_QBT_PASS"))
                else {
                    panic!("set TX_QBT_LOCAL=1, TX_QBT_API_KEY, or TX_QBT_USER + TX_QBT_PASS");
                };
                Qbt {
                    base: url,
                    user,
                    pass,
                    api_key: None,
                    local_auth: true,
                }
            }
        };
        q.add_magnet(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=torrentx-live-test",
        )
        .expect("qBittorrent should accept the magnet");
    }

    /// The Flatpak keeps its own config under `~/.var/app/...`; a native
    /// install keeps one under `~/.config`. Both can exist, and the Flatpak is
    /// the one people run, so it must be tried first.
    #[test]
    fn the_flatpak_config_is_tried_before_the_native_one() {
        let c = super::conf_candidates();
        assert_eq!(c.len(), 2, "{c:?}");
        assert!(
            c[0].to_string_lossy()
                .contains(".var/app/org.qbittorrent.qBittorrent"),
            "flatpak first: {:?}",
            c[0]
        );
        assert!(
            !c[1].to_string_lossy().contains(".var/app"),
            "native second: {:?}",
            c[1]
        );
    }

    /// The warning sits on the per-frame path, so it must print exactly once
    /// per process. Without the `Once` this counts 50.
    #[test]
    fn the_ambiguity_warning_fires_once_per_process() {
        let printed = (0..50).filter(|_| super::first_time()).count();
        assert_eq!(
            printed, 1,
            "the warning must print exactly once per process"
        );
    }

    /// Live check that the detection plumbing finds a real config file — the
    /// parser above is unit-tested, but a wrong path would silently do nothing.
    ///
    /// ```text
    /// XDG_CONFIG_HOME=/tmp/qbt-live/cfg cargo test --lib \
    ///   qbittorrent::tests::local_detection -- --ignored
    /// ```
    #[test]
    #[ignore = "needs a real qBittorrent config; point XDG_CONFIG_HOME at one"]
    fn local_detection_reads_the_real_config() {
        let l = local().expect("no qBittorrent.conf under XDG_CONFIG_HOME");
        println!("detected {:?}", l);
        assert!(l.port > 0, "{l:?}");
        assert!(l.enabled, "the probe config enables the Web UI: {l:?}");
    }

    /// 5.2+ API key: one request, Bearer auth, no login and no cookie.
    #[test]
    fn api_key_add_is_one_request_with_bearer() {
        let (base, seen) = mock("Ok.");
        let mut q = qbt(base);
        q.api_key = Some("qbt_0123456789abcdefghijklmnopqr".into());
        q.add_magnet("magnet:?xt=urn:btih:abc&dn=x").unwrap();
        let reqs = seen.lock().unwrap().clone();
        assert_eq!(reqs.len(), 1, "no login call: {reqs:?}");
        assert!(
            reqs[0].starts_with("POST /api/v2/torrents/add"),
            "{}",
            reqs[0]
        );
        assert!(
            reqs[0].contains("authorization: Bearer qbt_"),
            "{}",
            reqs[0]
        );
        assert!(!reqs[0].contains("cookie:"), "{}", reqs[0]);
    }

    /// `WebUI/LocalHostAuth=false`: the client trusts localhost, so no auth at all.
    #[test]
    fn localhost_bypass_sends_no_auth() {
        let (base, seen) = mock("Ok.");
        let mut q = qbt(base);
        q.local_auth = false;
        q.add_magnet("magnet:?xt=urn:btih:abc&dn=x").unwrap();
        let reqs = seen.lock().unwrap().clone();
        assert_eq!(reqs.len(), 1, "no login call: {reqs:?}");
        assert!(!reqs[0].contains("authorization:"), "{}", reqs[0]);
        assert!(!reqs[0].contains("cookie:"), "{}", reqs[0]);
    }

    #[test]
    fn parses_only_the_webui_section() {
        let t = "[BitTorrent]\nPort=9999\n[WebUI]\nEnabled=true\nPort=18080\n\
                 APIKey=qbt_0123456789abcdefghijklmnopqr\nLocalHostAuth=false\n";
        let l = parse_local_conf(t).unwrap();
        assert_eq!(l.port, 18080, "a Port under [BitTorrent] must not win");
        assert!(l.enabled);
        assert!(!l.local_auth);
        assert_eq!(
            l.api_key.as_deref(),
            Some("qbt_0123456789abcdefghijklmnopqr")
        );
    }

    #[test]
    fn defaults_match_qbittorrent_and_junk_keys_are_dropped() {
        let l = parse_local_conf("[WebUI]\nAPIKey=nope\n").unwrap();
        assert_eq!((l.port, l.enabled, l.local_auth), (8080, false, true));
        assert_eq!(l.api_key, None, "a malformed key must fall back to login");
        assert!(
            parse_local_conf("[BitTorrent]\nPort=1\n").is_none(),
            "no [WebUI] section = not a qBittorrent config"
        );
    }

    #[test]
    fn detection_fills_an_empty_url_and_a_disabled_webui_is_not_offered() {
        let cfg = Config::default();
        let detected = LocalQbt {
            port: 18080,
            api_key: Some("qbt_0123456789abcdefghijklmnopqr".into()),
            local_auth: false,
            enabled: true,
        };
        let q = Qbt::from_cfg_with(&cfg, Some(detected.clone())).expect("detected");
        assert_eq!(q.base, "http://localhost:18080");
        assert_eq!(q.api_key, detected.api_key);
        assert!(!q.local_auth);

        let off = LocalQbt {
            enabled: false,
            ..detected
        };
        assert!(
            Qbt::from_cfg_with(&cfg, Some(off)).is_none(),
            "a disabled Web UI is not a usable client"
        );
        assert!(Qbt::from_cfg_with(&cfg, None).is_none());
    }

    /// A URL in the config means detection never runs — so it must not stat the
    /// local configs, and must not warn about the two-config ambiguity.
    #[test]
    fn an_explicit_url_does_not_probe_the_local_config() {
        let cfg = Config {
            qbittorrent_url: "http://127.0.0.1:9999".into(),
            ..Config::default()
        };
        let q = Qbt::from_cfg(&cfg).expect("the URL alone is enough");
        assert_eq!(q.base, "http://127.0.0.1:9999");
        assert!(q.local_auth, "a configured URL keeps the login path");
        assert!(q.api_key.is_none());
    }

    #[test]
    fn an_explicit_url_wins_over_detection() {
        let cfg = Config {
            qbittorrent_url: "http://localhost:8080/".into(),
            ..Config::default()
        };
        let detected = LocalQbt {
            port: 18080,
            api_key: Some("qbt_0123456789abcdefghijklmnopqr".into()),
            local_auth: false,
            enabled: true,
        };
        let q = Qbt::from_cfg_with(&cfg, Some(detected)).expect("configured");
        assert_eq!(q.base, "http://localhost:8080", "trailing slash trimmed");
        assert_eq!(
            q.api_key, None,
            "the detected key belongs to another instance"
        );
        assert!(q.local_auth, "an explicit URL always logs in");
    }

    #[test]
    fn an_explicit_localhost_url_reuses_the_matching_config_key() {
        let cfg = Config {
            qbittorrent_url: "http://localhost:8080".into(),
            ..Config::default()
        };
        let detected = LocalQbt {
            port: 8080,
            api_key: Some("qbt_0123456789abcdefghijklmnopqr".into()),
            local_auth: true,
            enabled: true,
        };
        let q = Qbt::from_cfg_with(&cfg, Some(detected)).expect("configured");
        assert_eq!(
            q.api_key.as_deref(),
            Some("qbt_0123456789abcdefghijklmnopqr")
        );
    }
}

#[cfg(test)]
mod check_tests {
    use super::*;

    #[test]
    fn check_reports_the_version_and_treats_failed_login_as_error() {
        let (base, seen) = tests::mock("Ok.");
        let r = Qbt {
            base,
            user: "admin".into(),
            pass: "secret".into(),
            api_key: None,
            local_auth: true,
        }
        .check()
        .unwrap();
        assert!(r.starts_with("qBittorrent "), "{r}");
        let reqs = seen.lock().unwrap().clone();
        assert!(
            reqs.iter()
                .any(|q| q.starts_with("GET /api/v2/app/version")),
            "{reqs:?}"
        );
        let (base, _) = tests::mock_with("Fails.", false);
        let q = Qbt {
            base,
            user: "admin".into(),
            pass: "wrong".into(),
            api_key: None,
            local_auth: true,
        };
        assert!(q.check().unwrap_err().contains("login failed"));
    }
}
