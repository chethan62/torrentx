//! Cardigann glue over the **C ABI** of `cardigann-rs`
//! (github.com/chethan62/cardigann-rs, `include/cardigann.h`): TorrentX owns
//! the configuration (definitions dir, FlareSolverr override, link overrides,
//! timeout) and drives the engine through the same `extern "C"` surface any
//! C/C++/Go embedder would use — JSON in, JSON out, a handle we free.

use crate::jackett::TorrentResult;
use cardigann::ffi;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char};
use std::path::PathBuf;
use std::sync::OnceLock;

/// `--flaresolverr <url>` overrides `config.json` for the process.
static FS_OVERRIDE: OnceLock<String> = OnceLock::new();

pub fn set_flaresolverr_override(url: &str) {
    let _ = FS_OVERRIDE.set(url.to_string());
}

/// Same directory the in-tree module used, so already-synced definitions stay
/// valid.
fn defs_dir() -> PathBuf {
    // Android has no XDG dirs and the process cwd is "/" (unwritable), so the
    // definitions live in the app's private storage like config.json does.
    #[cfg(target_os = "android")]
    let base = crate::android_data_dir().unwrap_or_else(|| PathBuf::from("."));
    #[cfg(not(target_os = "android"))]
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("torrentx").join("cardigann").join("definitions")
}

fn cstr(s: &str) -> Result<CString, String> {
    CString::new(s).map_err(|e| format!("cardigann: {e}"))
}

/// Thread-local `cardigann_last_error()` from the ABI.
fn last_error() -> String {
    let p = ffi::cardigann_last_error();
    if p.is_null() {
        return "cardigann: unknown error".into();
    }
    // SAFETY: the ABI returns a valid NUL-terminated thread-local string.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// Owned `CardigannClient*`; frees the handle on drop.
struct Handle(*mut ffi::CardigannClient);

impl Drop for Handle {
    fn drop(&mut self) {
        ffi::cardigann_client_free(self.0);
    }
}

/// User-authored definition YAMLs (Settings → Cardigann). Materialized into the
/// engine's definitions directory on every client build so they survive the
/// catalogue refresh (a custom file with a catalogue id wins until the next
/// refresh overwrites that id's file).
pub(crate) fn custom_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    let base = crate::android_data_dir().unwrap_or_else(|| PathBuf::from("."));
    #[cfg(not(target_os = "android"))]
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("torrentx").join("custom-definitions")
}

/// Ids of the saved custom definitions, sorted.
pub(crate) fn custom_ids() -> Vec<String> {
    let mut ids: Vec<String> = std::fs::read_dir(custom_dir())
        .map(|it| {
            it.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().into_owned();
                    n.strip_suffix(".yml").map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    ids
}

/// The saved YAML for a custom definition id.
pub(crate) fn custom_yaml(id: &str) -> Option<String> {
    std::fs::read_to_string(custom_dir().join(format!("{id}.yml"))).ok()
}

fn valid_custom_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Copy every custom definition into `dir` (the engine's definitions dir).
pub(crate) fn materialize_custom(dir: &std::path::Path) -> Result<(), String> {
    let cdir = custom_dir();
    let Ok(it) = std::fs::read_dir(&cdir) else {
        return Ok(());
    };
    for e in it.filter_map(|e| e.ok()) {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".yml") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(e.path()) else {
            continue;
        };
        let dest = dir.join(&name);
        if std::fs::read_to_string(&dest).ok().as_deref() != Some(text.as_str()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            std::fs::write(&dest, text).map_err(|e| format!("{}: {e}", dest.display()))?;
        }
    }
    Ok(())
}

/// Validate and store a custom definition YAML (`id:` must match, `type:
/// public`), then materialize it into the definitions dir.
pub(crate) fn save_custom(id: &str, yaml: &str) -> Result<(), String> {
    if !valid_custom_id(id) {
        return Err("id: use letters, digits, '-', '_' or '.'".into());
    }
    let parsed: serde_json::Value =
        serde_saphyr::from_str(yaml).map_err(|e| format!("YAML: {e}"))?;
    match parsed.get("id").and_then(|v| v.as_str()) {
        Some(v) if v == id => {}
        Some(v) => return Err(format!("YAML id '{v}' must equal the file id '{id}'")),
        None => return Err("YAML needs an `id:` field".into()),
    }
    if parsed.get("type").and_then(|v| v.as_str()) != Some("public") {
        return Err("YAML needs `type: public`".into());
    }
    let cdir = custom_dir();
    std::fs::create_dir_all(&cdir).map_err(|e| format!("{}: {e}", cdir.display()))?;
    let path = cdir.join(format!("{id}.yml"));
    std::fs::write(&path, yaml).map_err(|e| format!("{}: {e}", path.display()))?;
    materialize_custom(&defs_dir())
}

/// Remove a custom definition (its config copy and the definitions-dir copy).
pub(crate) fn delete_custom(id: &str) -> Result<(), String> {
    if !valid_custom_id(id) {
        return Err("bad id".into());
    }
    let _ = std::fs::remove_file(custom_dir().join(format!("{id}.yml")));
    let _ = std::fs::remove_file(defs_dir().join(format!("{id}.yml")));
    Ok(())
}

impl Handle {
    fn new(timeout_secs: u64, dir: Option<PathBuf>) -> Result<Self, String> {
        let cfg_file = crate::config::load_cfg();
        // Custom YAMLs belong to TorrentX's own definitions dir; an explicit
        // dir (tests/embedders) is used as-is.
        let (dir, own_dir) = match dir {
            Some(d) => (d, false),
            None => (defs_dir(), true),
        };
        if own_dir {
            materialize_custom(&dir)?;
        }
        let cdir = cstr(&dir.to_string_lossy())?;
        let fs_url = FS_OVERRIDE
            .get()
            .cloned()
            .unwrap_or(cfg_file.flaresolverr_url);
        let cfs = cstr(&fs_url)?;
        let h = ffi::cardigann_client_new(cdir.as_ptr(), cfs.as_ptr(), timeout_secs);
        if h.is_null() {
            return Err(last_error());
        }
        let handle = Handle(h);
        for (id, urls) in &cfg_file.cardigann_links {
            for url in urls {
                let (cid, curl) = (cstr(id)?, cstr(url)?);
                if ffi::cardigann_add_link(handle.0, cid.as_ptr(), curl.as_ptr()) != 0 {
                    return Err(last_error());
                }
            }
        }
        for id in &cfg_file.cardigann_disabled {
            let cid = cstr(id)?;
            if ffi::cardigann_set_disabled(handle.0, cid.as_ptr(), 1) != 0 {
                return Err(last_error());
            }
        }
        for (id, kv) in &cfg_file.cardigann_config {
            for (key, val) in kv {
                let (cid, ckey, cval) = (cstr(id)?, cstr(key)?, cstr(val)?);
                if ffi::cardigann_set_config(handle.0, cid.as_ptr(), ckey.as_ptr(), cval.as_ptr())
                    != 0
                {
                    return Err(last_error());
                }
            }
        }
        Ok(handle)
    }
}

/// One edit-ready `settings:` input from a definition's YAML.
#[derive(Clone, Debug, serde::Deserialize)]
pub(crate) struct SettingMeta {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub label: String,
    pub default: Option<String>,
    #[serde(default)]
    pub options: BTreeMap<String, String>,
}

/// Catalogue row for the Settings → Cardigann editor.
#[derive(Clone, Debug, serde::Deserialize)]
pub(crate) struct DefInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub settings: Vec<SettingMeta>,
}

/// Every public definition with its editable settings inputs (JSON from the ABI).
pub(crate) fn definitions() -> Result<Vec<DefInfo>, String> {
    let h = Handle::new(15, None)?;
    json_call(ffi::cardigann_definitions(h.0))
}

/// Copy a JSON string returned by the ABI and free the C allocation.
fn json_call<T: serde::de::DeserializeOwned>(p: *mut c_char) -> Result<T, String> {
    if p.is_null() {
        return Err(last_error());
    }
    // SAFETY: the ABI returns a valid NUL-terminated string owned by us.
    let text = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    ffi::cardigann_string_free(p);
    serde_json::from_str(&text).map_err(|e| format!("cardigann: JSON: {e}"))
}

fn map(r: cardigann::Torrent) -> TorrentResult {
    TorrentResult {
        title: r.title,
        tracker: r.tracker,
        category_desc: r.category_desc,
        size: r.size,
        seeders: r.seeders,
        peers: r.peers,
        publish_date: r.publish_date,
        magnet_uri: r.magnet_uri,
        link: r.link,
        details: r.details,
        also_on: r.also_on,
    }
}

/// One definition, end to end.
pub fn search_one(id: &str, keywords: &str, cat: &str) -> Result<Vec<TorrentResult>, String> {
    let h = Handle::new(20, None)?;
    let (cid, cq, cc) = (cstr(id)?, cstr(keywords)?, cstr(cat)?);
    let rows: Vec<cardigann::Torrent> = json_call(ffi::cardigann_search(
        h.0,
        cid.as_ptr(),
        cq.as_ptr(),
        cc.as_ptr(),
    ))?;
    Ok(rows.into_iter().map(map).collect())
}

/// Every runnable public definition under one id.
pub fn search_all(
    keywords: &str,
    cat: &str,
    timeout_secs: u64,
) -> Result<Vec<TorrentResult>, String> {
    let h = Handle::new(timeout_secs, None)?;
    let (cq, cc) = (cstr(keywords)?, cstr(cat)?);
    let rows: Vec<cardigann::Torrent> =
        json_call(ffi::cardigann_search_all(h.0, cq.as_ptr(), cc.as_ptr()))?;
    Ok(rows.into_iter().map(map).collect())
}

enum StreamMsg {
    Rows(Vec<cardigann::Torrent>),
    Fail(String, String),
    End,
}

/// Worker-thread callback for `cardigann_search_stream`: forwards each
/// definition's rows / error into the channel behind `user_data`.
unsafe extern "C" fn stream_cb(
    def_id: *const c_char,
    rows_json: *const c_char,
    error: *const c_char,
    done: std::ffi::c_int,
    user_data: *mut std::ffi::c_void,
) {
    // SAFETY: user_data is a leaked Box<Sender> that outlives request_free,
    // which joins this worker before it is reclaimed.
    let tx = unsafe { &*(user_data as *const std::sync::mpsc::Sender<StreamMsg>) };
    if done != 0 {
        let _ = tx.send(StreamMsg::End);
        return;
    }
    // SAFETY: the ABI passes NUL-terminated thread-local strings for the call.
    let id = if def_id.is_null() {
        "?".to_string()
    } else {
        unsafe { CStr::from_ptr(def_id) }
            .to_string_lossy()
            .into_owned()
    };
    if !rows_json.is_null() {
        let text = unsafe { CStr::from_ptr(rows_json) }.to_string_lossy();
        match serde_json::from_str::<Vec<cardigann::Torrent>>(&text) {
            Ok(rows) => {
                let _ = tx.send(StreamMsg::Rows(rows));
            }
            Err(e) => {
                let _ = tx.send(StreamMsg::Fail(id, format!("cardigann: JSON: {e}")));
            }
        }
    } else if !error.is_null() {
        let why = unsafe { CStr::from_ptr(error) }
            .to_string_lossy()
            .into_owned();
        let _ = tx.send(StreamMsg::Fail(id, why));
    }
}

/// Cap on one definition's HTTP deadline in the streaming fan-out: 12
/// definitions run at once, so a dead/Cloudflare-walled site holding the full
/// 12 s HTTP cap made the search tail 30–50 s long. Healthy sites answer well
/// inside 8 s; slower ones fail fast and are named in the status bar.
const PER_DEF_TIMEOUT_SECS: u64 = 8;

fn per_def_timeout(requested: u64) -> u64 {
    requested.clamp(1, PER_DEF_TIMEOUT_SECS)
}

/// Streaming form of [`search_all`]: `on_rows` fires per definition as soon as
/// its rows land (the table fills progressively instead of waiting for the
/// slowest site), and per-definition failures are returned rather than
/// discarding the whole source. Stops before the next definition and cancels
/// the worker as soon as `cancelled()` turns true (a newer search started);
/// rows/failures from the abandoned fan-out are not delivered.
pub fn search_all_stream_cancellable(
    keywords: &str,
    cat: &str,
    timeout_secs: u64,
    cancelled: &dyn Fn() -> bool,
    on_rows: &mut dyn FnMut(Vec<TorrentResult>),
) -> Result<(usize, Vec<(String, String)>), String> {
    search_all_stream_in(None, keywords, cat, timeout_secs, cancelled, on_rows)
}

fn search_all_stream_in(
    dir: Option<PathBuf>,
    keywords: &str,
    cat: &str,
    timeout_secs: u64,
    cancelled: &dyn Fn() -> bool,
    on_rows: &mut dyn FnMut(Vec<TorrentResult>),
) -> Result<(usize, Vec<(String, String)>), String> {
    let h = Handle::new(per_def_timeout(timeout_secs), dir)?;
    let (cq, cc) = (cstr(keywords)?, cstr(cat)?);
    let (tx, rx) = std::sync::mpsc::channel::<StreamMsg>();
    let user = Box::into_raw(Box::new(tx.clone()));
    let req = ffi::cardigann_search_stream(
        h.0,
        std::ptr::null(),
        cq.as_ptr(),
        cc.as_ptr(),
        Some(stream_cb),
        user.cast(),
    );
    if req.is_null() {
        // SAFETY: the worker was never started, nothing else holds `user`.
        drop(unsafe { Box::from_raw(user) });
        return Err(last_error());
    }
    let mut total = 0usize;
    let mut failed: Vec<(String, String)> = Vec::new();
    loop {
        if cancelled() {
            ffi::cardigann_request_cancel(req);
            failed.clear();
            break;
        }
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(StreamMsg::Rows(rows)) => {
                if rows.is_empty() {
                    continue;
                }
                total += rows.len();
                on_rows(rows.into_iter().map(map).collect());
            }
            Ok(StreamMsg::Fail(id, why)) => failed.push((id, why)),
            Ok(StreamMsg::End) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    ffi::cardigann_request_free(req);
    // SAFETY: request_free joined the worker, so the callback can no longer
    // touch the boxed Sender; our own clones go with `tx` / `rx`.
    drop(unsafe { Box::from_raw(user) });
    Ok((total, failed))
}

/// `--audit`: coverage report over the definitions directory.
pub fn run_audit(refresh: bool, json: bool, dir: Option<PathBuf>) -> Result<(), String> {
    let h = Handle::new(20, dir.clone())?;
    if dir.is_none() && ffi::cardigann_sync(h.0, int_bool(refresh)) < 0 {
        return Err(last_error());
    }
    let a: cardigann::Audit = json_call(ffi::cardigann_audit(h.0))?;
    if json {
        let rows: Vec<serde_json::Value> = a
            .defs
            .iter()
            .map(|d| {
                serde_json::json!({
                    "id": d.id,
                    "runnable": d.unsupported.is_empty(),
                    "unsupported": d.unsupported,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&rows).unwrap_or_default()
        );
        return Ok(());
    }
    println!(
        "definitions: {} total, {} public, {} runnable ({} private skipped)",
        a.total, a.public, a.runnable, a.private
    );
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for d in &a.defs {
        for u in &d.unsupported {
            *counts.entry(u.as_str()).or_default() += 1;
        }
    }
    println!("blocked public definitions:");
    for d in a.defs.iter().filter(|d| !d.unsupported.is_empty()) {
        println!("  {:<24} {}", d.id, d.unsupported.join(", "));
    }
    let mut c: Vec<(&str, usize)> = counts.into_iter().collect();
    c.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(y.0)));
    println!("unsupported features (public defs):");
    for (f, n) in c {
        println!("  {n:>3}  {f}");
    }
    for e in &a.errors {
        eprintln!("cardigann: {e}");
    }
    Ok(())
}

fn int_bool(b: bool) -> std::ffi::c_int {
    if b { 1 } else { 0 }
}

#[cfg(test)]
mod timeout_tests {
    #[test]
    fn per_definition_timeout_is_capped_but_keeps_small_values() {
        assert_eq!(super::per_def_timeout(45), 8);
        assert_eq!(super::per_def_timeout(20), 8);
        assert_eq!(super::per_def_timeout(5), 5);
        assert_eq!(super::per_def_timeout(0), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The adapter's JSON path works through the C ABI: a one-definition temp
    /// dir audits as 1 public / 1 runnable and frees the handle + string.
    #[test]
    fn audit_over_the_c_abi() {
        let dir = std::env::temp_dir().join(format!("tx-cg-ffi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("x.yml"),
            "id: x\ntype: public\nlinks:\n  - https://x.invalid/\nsearch:\n  paths:\n    - path: s\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n",
        )
        .unwrap();
        let h = Handle::new(5, Some(dir.clone())).unwrap();
        let a: cardigann::Audit = json_call(ffi::cardigann_audit(h.0)).unwrap();
        assert_eq!((a.total, a.public, a.runnable), (1, 1, 1));
        let ids: Vec<String> = json_call(ffi::cardigann_runnable_ids(h.0)).unwrap();
        assert_eq!(ids, vec!["x".to_string()]);
        drop(h);

        let bad = json_call::<Vec<cardigann::Torrent>>(ffi::cardigann_search(
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
        ));
        let err = bad.expect_err("null client must fail");
        assert!(err.contains("null client"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `search_all_stream` reaches the UI through the C callback: rows arrive
    /// per definition in batches, failures come back separately.
    #[test]
    fn stream_yields_rows_and_collects_failures() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut s = stream.unwrap();
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let body = "<table><tr><td><a href=\"magnet:?xt=urn:btih:abc\">Mock Ubuntu ISO</a></td></tr></table>";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        let base = std::env::temp_dir().join(format!("tx-cg-stream-{}", std::process::id()));
        let dir = base.join("definitions");
        std::fs::create_dir_all(&dir).unwrap();
        // Fresh `fetched_at` beside `definitions/` so the client does not try
        // to sync the whole Jackett catalogue into the temp dir.
        std::fs::write(
            base.join("fetched_at"),
            std::time::UNIX_EPOCH
                .elapsed()
                .map(|d| d.as_secs())
                .unwrap_or(0)
                .to_string(),
        )
        .unwrap();
        std::fs::write(
            dir.join("mock.yml"),
            format!(
                "id: mock\ntype: public\nlinks:\n  - http://127.0.0.1:{port}/\nsearch:\n  paths:\n    - path: s?q={{{{ .Keywords }}}}\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n    magnet:\n      selector: a\n      attribute: href\n"
            ),
        )
        .unwrap();
        let mut batches: Vec<Vec<TorrentResult>> = Vec::new();
        let (total, failed) = search_all_stream_in(
            Some(dir.clone()),
            "ubuntu",
            "All",
            5,
            &|| false,
            &mut |rows| {
                batches.push(rows);
            },
        )
        .unwrap();
        assert!(
            failed.is_empty(),
            "unexpected definition failures: {failed:?}"
        );
        assert_eq!(total, 1);
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0][0].title, "Mock Ubuntu ISO");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn custom_yaml_save_validate_delete_roundtrip() {
        let id = format!("cgtest-{}", std::process::id());
        assert!(
            save_custom(&id, "id: other\ntype: public\n")
                .unwrap_err()
                .contains("must equal")
        );
        assert!(save_custom(&id, "id: x\n").is_err());
        let yaml = format!(
            "id: {id}\ntype: public\nlinks:\n  - https://example.org/\nsearch:\n  paths:\n    - path: \"s?q={{{{ .Keywords }}}}\"\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n"
        );
        save_custom(&id, &yaml).unwrap();
        assert_eq!(custom_yaml(&id).as_deref(), Some(yaml.as_str()));
        assert!(custom_ids().contains(&id));
        let materialized = defs_dir().join(format!("{id}.yml"));
        assert!(
            materialized.exists(),
            "custom YAML copied into the defs dir"
        );
        delete_custom(&id).unwrap();
        assert!(!custom_ids().contains(&id));
        assert!(!materialized.exists());
    }
}
