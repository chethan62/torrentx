//! Cardigann glue: the engine lives in the `cardigann-rs` crate
//! (github.com/chethan62/cardigann-rs). TorrentX contributes its config
//! (definitions dir, FlareSolverr override, link overrides) and maps the
//! crate's `Torrent` rows onto `TorrentResult`.

use crate::jackett::TorrentResult;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::OnceLock;

/// `--flaresolverr <url>` overrides `config.json` for the process.
static FS_OVERRIDE: OnceLock<String> = OnceLock::new();

pub fn set_flaresolverr_override(url: &str) {
    let _ = FS_OVERRIDE.set(url.to_string());
}

/// Same directory the in-tree module used, so already-synced definitions stay
/// valid after the split.
fn defs_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("torrentx")
        .join("cardigann")
        .join("definitions")
}

fn client(timeout_secs: u64, dir: Option<PathBuf>) -> cardigann::Client {
    let cfg_file = crate::config::load_cfg();
    cardigann::Client::new(cardigann::Config {
        defs_dir: dir.unwrap_or_else(defs_dir),
        flaresolverr_url: FS_OVERRIDE
            .get()
            .cloned()
            .unwrap_or(cfg_file.flaresolverr_url),
        links: cfg_file.cardigann_links,
        timeout_secs,
        ..cardigann::Config::default()
    })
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
    client(20, None)
        .search(id, keywords, cat)
        .map(|v| v.into_iter().map(map).collect())
}

/// Every runnable public definition under one id.
pub fn search_all(
    keywords: &str,
    cat: &str,
    timeout_secs: u64,
) -> Result<Vec<TorrentResult>, String> {
    client(timeout_secs, None)
        .search_all(keywords, cat)
        .map(|v| v.into_iter().map(map).collect())
}

/// `--audit`: coverage report over the definitions directory.
pub fn run_audit(refresh: bool, json: bool, dir: Option<PathBuf>) -> Result<(), String> {
    let cx = client(20, dir.clone());
    if dir.is_none() {
        cx.sync(refresh)?;
    }
    let a = cx.audit();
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
