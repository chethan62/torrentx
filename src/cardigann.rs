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
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("torrentx")
        .join("cardigann")
        .join("definitions")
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

impl Handle {
    fn new(timeout_secs: u64, dir: Option<PathBuf>) -> Result<Self, String> {
        let cfg_file = crate::config::load_cfg();
        let dir = dir.unwrap_or_else(defs_dir);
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
        Ok(handle)
    }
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
}
