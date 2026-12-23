//! Cardigann (Jackett YAML) definitions — the clean-room public-indexer
//! engine's data source.
//!
//! This module syncs the definitions into the user's data dir and audits them
//! against the subset of the format the engine intends to implement; field
//! extraction lives here once the audit says what to build.
//!
//! The definitions are GPL-2.0 content from Jackett and are fetched at runtime,
//! never bundled, so the crate stays MIT OR Apache-2.0.
// serde-saphyr is a safe-Rust YAML parser; serde_yaml_ng pulls unsafe-libyaml
// (RUSTSEC unmaintained), which cargo deny rejects.
pub mod extract;
pub mod tpl;

use serde_json::Value as Yaml;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const LIST_URL: &str =
    "https://api.github.com/repos/Jackett/Jackett/contents/src/Jackett.Common/Definitions";
const MAX_AGE_SECS: u64 = 24 * 3600;
const WORKERS: usize = 8;

/// Filters the MVP engine intends to implement. Anything else makes a
/// definition un-runnable until it is added — the audit is how demand is
/// counted instead of guessed.
const SUPPORTED_FILTERS: &[&str] = &[
    "re_replace",
    "replace",
    "regexp",
    "dateparse",
    "append",
    "prepend",
    "split",
    "trim",
    "tolower",
    "urldecode",
    "andmatch",
    "timeago",
    "fuzzytime",
    "validfilename",
    "querystring",
];
/// Template builtins/keywords the MVP renderer handles (paths, selectors and
/// `text:` are Go templates too, so this is not optional).
const SUPPORTED_TPL: &[&str] = &[
    "if",
    "else",
    "end",
    "and",
    "or",
    "not",
    "eq",
    "ne",
    "join",
    "re_replace",
    "range",
];

pub fn defs_dir() -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("torrentx").join("cardigann").join("definitions")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn count_yml(dir: &Path) -> usize {
    fs::read_dir(dir)
        .map(|it| {
            it.filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().ends_with(".yml"))
                .count()
        })
        .unwrap_or(0)
}

fn stamp_path(dir: &Path) -> PathBuf {
    dir.with_file_name("fetched_at")
}

/// Fetch Jackett's definitions into `defs_dir()` unless the cache is under a
/// day old. Offline and the dir already has files: keep using the cache.
pub fn sync_defs(force: bool) -> Result<usize, String> {
    let dir = defs_dir();
    let have = count_yml(&dir);
    let fresh = !force
        && have > 0
        && fs::read_to_string(stamp_path(&dir))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .is_some_and(|t| now_secs().saturating_sub(t) < MAX_AGE_SECS);
    if fresh {
        return Ok(have);
    }
    match fetch_all(&dir) {
        Ok(n) => Ok(n),
        Err(e) if have > 0 => {
            eprintln!("cardigann: sync failed ({e}); using {have} cached definitions");
            Ok(have)
        }
        Err(e) => Err(e),
    }
}

fn fetch_all(dir: &Path) -> Result<usize, String> {
    let client = crate::jackett::shared_client();
    let resp = client
        .get(LIST_URL)
        .header("User-Agent", "torrentx")
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| format!("definitions listing: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("definitions listing: HTTP {}", resp.status()));
    }
    let listing: Vec<serde_json::Value> = resp
        .json()
        .map_err(|e| format!("definitions listing: {e}"))?;
    let files: Vec<(String, String)> = listing
        .iter()
        .filter_map(|e| {
            let name = e["name"].as_str()?;
            if !name.ends_with(".yml") {
                return None;
            }
            Some((name.to_string(), e["download_url"].as_str()?.to_string()))
        })
        .collect();
    if files.is_empty() {
        return Err("definitions listing: no .yml entries".into());
    }
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;

    // Scoped threads: every handle is joined by the scope ending, so a dead
    // worker costs its chunk, not a hang (no watchdog needed).
    let per = files.len().div_ceil(WORKERS);
    let results: Vec<Result<usize, String>> = std::thread::scope(|s| {
        let handles: Vec<_> = files
            .chunks(per)
            .map(|chunk| {
                s.spawn(move || -> Result<usize, String> {
                    let mut n = 0;
                    for (name, url) in chunk {
                        let body = client
                            .get(url)
                            .header("User-Agent", "torrentx")
                            .send()
                            .and_then(|r| r.error_for_status())
                            .and_then(|r| r.text())
                            .map_err(|e| format!("{name}: {e}"))?;
                        let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
                        fs::write(&tmp, body).map_err(|e| format!("{name}: {e}"))?;
                        fs::rename(&tmp, dir.join(name)).map_err(|e| format!("{name}: {e}"))?;
                        n += 1;
                    }
                    Ok(n)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err("definition worker panicked".into()))
            })
            .collect()
    });
    let mut total = 0;
    for r in results {
        total += r?;
    }
    let _ = fs::write(stamp_path(dir), now_secs().to_string());
    Ok(total)
}

#[derive(Clone)]
pub struct DefAudit {
    pub id: String,
    pub unsupported: Vec<String>,
}

pub struct Audit {
    pub total: usize,
    pub public: usize,
    pub private: usize,
    pub runnable: usize,
    pub defs: Vec<DefAudit>,
    pub errors: Vec<String>,
}

fn get<'a>(v: &'a Yaml, key: &str) -> Option<&'a Yaml> {
    v.get(key)
}

fn classify_filter(name: &str, out: &mut BTreeSet<String>) {
    if SUPPORTED_FILTERS.contains(&name) {
        return;
    }
    if name == "info_flaresolverr" {
        out.insert("flaresolverr".into());
        return;
    }
    match name.strip_prefix("info_") {
        Some(rest) => out.insert(format!("info:{rest}")),
        None => out.insert(format!("filter:{name}")),
    };
}

fn classify_input(ty: &str, out: &mut BTreeSet<String>) {
    match ty {
        "text" | "select" | "checkbox" | "password" | "info" | "info_category_8000" => {}
        "info_flaresolverr" => {
            out.insert("flaresolverr".into());
        }
        other => {
            out.insert(format!("input:{other}"));
        }
    }
}

fn scan_yaml(v: &Yaml, out: &mut BTreeSet<String>) {
    match v {
        Yaml::String(s) => scan_template(s, out),
        Yaml::Array(seq) => seq.iter().for_each(|x| scan_yaml(x, out)),
        Yaml::Object(m) => {
            for (k, val) in m {
                let key = k.as_str();
                if key == "settings" {
                    // `settings:` entries are inputs; their `type:` names the
                    // widget or a marker (info_flaresolverr = FlareSolverr).
                    let lists: Vec<&Yaml> = match val {
                        Yaml::Array(_) => vec![val],
                        Yaml::Object(groups) => groups.values().collect(),
                        _ => Vec::new(),
                    };
                    for list in lists {
                        for it in list.as_array().into_iter().flatten() {
                            if let Some(t) = get(it, "type").and_then(Yaml::as_str) {
                                classify_input(t, out);
                            }
                        }
                    }
                    continue;
                }
                if matches!(key, "filters" | "keywordsfilters") {
                    if let Some(seq) = val.as_array() {
                        for it in seq {
                            if let Some(name) = get(it, "name").and_then(Yaml::as_str) {
                                classify_filter(name, out);
                            }
                        }
                    }
                    continue;
                }
                scan_yaml(val, out);
            }
        }
        _ => {}
    }
}

/// Flag template tokens the MVP renderer does not have: the first token of
/// every term (start of `{{ }}`, after `(`, after `|`) — those are the
/// functions. `.Fields`, `$locals`, strings and numbers are skipped.
fn scan_template(s: &str, out: &mut BTreeSet<String>) {
    let mut rest = s;
    while let Some(i) = rest.find("{{") {
        rest = &rest[i + 2..];
        let Some(j) = rest.find("}}") else { break };
        scan_expr(&rest[..j], out);
        rest = &rest[j + 2..];
    }
}

fn scan_expr(expr: &str, out: &mut BTreeSet<String>) {
    let b: Vec<char> = expr
        .trim_matches(|c: char| c == '-' || c.is_whitespace())
        .chars()
        .collect();
    let mut expect_fn = true;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == '"' || c == '`' {
            let q = c;
            i += 1;
            while i < b.len() && b[i] != q {
                if q == '"' && b[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            expect_fn = false;
        } else if c == '.' || c == '$' {
            i += 1;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_' || b[i] == '.') {
                i += 1;
            }
            expect_fn = false;
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '.' || b[i] == '_') {
                i += 1;
            }
            expect_fn = false;
        } else if c == '(' || c == '|' {
            expect_fn = true;
            i += 1;
        } else if c == ')' || c == ',' || c == ':' || c == '=' {
            i += 1;
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            let w: String = b[start..i].iter().collect();
            if expect_fn
                && !SUPPORTED_TPL.contains(&w.as_str())
                && !matches!(w.as_str(), "true" | "false")
            {
                out.insert(format!("tpl:{w}"));
            }
            expect_fn = false;
        } else {
            i += 1;
        }
    }
}

/// Option defaults a definition declares in `settings:`, as template text.
/// `{{ .Config.x }}` renders these; a missing key renders empty (and an empty
/// `.Config.x` is what an `if` treats as false).
pub fn config_defaults(def: &Yaml) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let lists: Vec<&Yaml> = match get(def, "settings") {
        Some(Yaml::Array(_)) => vec![get(def, "settings").unwrap()],
        Some(Yaml::Object(groups)) => groups.values().collect(),
        _ => Vec::new(),
    };
    for list in lists {
        for it in list.as_array().into_iter().flatten() {
            let Some(name) = get(it, "name").and_then(Yaml::as_str) else {
                continue;
            };
            let val = match get(it, "default") {
                Some(Yaml::String(s)) => s.clone(),
                Some(Yaml::Bool(b)) => b.to_string(),
                Some(Yaml::Number(n)) => n.to_string(),
                _ => continue,
            };
            out.insert(name.to_string(), val);
        }
    }
    // `.Config.sitelink` is Jackett's built-in name for the indexer's first
    // link (yts/nekobt rewrite absolute URLs with it).
    if !out.contains_key("sitelink")
        && let Some(link) = get(def, "links")
            .and_then(Yaml::as_array)
            .and_then(|l| l.first())
            .and_then(Yaml::as_str)
    {
        // With its trailing slash, as the definitions concatenate it with
        // relative paths (`{{ .Config.sitelink }}description.php`).
        out.insert("sitelink".into(), link.to_string());
    }
    out
}

fn audit_one(dir: &Path, file: &str, a: &mut Audit) {
    let text = match fs::read_to_string(dir.join(file)) {
        // torrent-pirat.yml (and a few others) start with a UTF-8 BOM.
        Ok(t) => t.trim_start_matches('\u{feff}').to_string(),
        Err(e) => {
            a.errors.push(format!("{file}: {e}"));
            return;
        }
    };
    let v: Yaml = match serde_saphyr::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            a.errors.push(format!("{file}: {e}"));
            return;
        }
    };
    if get(&v, "type").and_then(Yaml::as_str) != Some("public") {
        a.private += 1;
        return;
    }
    a.public += 1;
    let id = get(&v, "id")
        .and_then(Yaml::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| file.trim_end_matches(".yml").to_string());
    let mut s = BTreeSet::new();
    if get(&v, "login").is_some() {
        s.insert("login".to_string());
    }
    if get(&v, "certificates").is_some() {
        s.insert("certificates".to_string());
    }
    scan_yaml(&v, &mut s);
    if s.is_empty() {
        a.runnable += 1;
    }
    a.defs.push(DefAudit {
        id,
        unsupported: s.into_iter().collect(),
    });
}

pub fn audit_dir(dir: &Path) -> Audit {
    let mut a = Audit {
        total: 0,
        public: 0,
        private: 0,
        runnable: 0,
        defs: Vec::new(),
        errors: Vec::new(),
    };
    let mut files: Vec<String> = match fs::read_dir(dir) {
        Ok(it) => it
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".yml"))
            .collect(),
        Err(e) => {
            a.errors.push(format!("{}: {e}", dir.display()));
            return a;
        }
    };
    files.sort();
    a.total = files.len();
    for f in &files {
        audit_one(dir, f, &mut a);
    }
    a.defs.sort_by(|x, y| x.id.cmp(&y.id));
    a
}

pub fn run_audit(refresh: bool, json: bool, dir: Option<PathBuf>) -> Result<(), String> {
    let dir = match dir {
        Some(d) => d,
        None => {
            sync_defs(refresh)?;
            defs_dir()
        }
    };
    let a = audit_dir(&dir);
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

/// Picker label → the ids the definition's `caps.categories` lists for it.
/// `All` (or an unknown label) asks for no category, never zero rows.
fn cat_ids(def: &Yaml, cat: &str) -> Vec<String> {
    if cat.is_empty() || cat.eq_ignore_ascii_case("all") {
        return Vec::new();
    }
    let mut out = Vec::new();
    let Some(list) = get(def, "caps")
        .and_then(|c| get(c, "categories"))
        .and_then(Yaml::as_array)
    else {
        return out;
    };
    for c in list {
        let name = get(c, "name").and_then(Yaml::as_str).unwrap_or_default();
        if name.eq_ignore_ascii_case(cat) {
            if let Some(id) = get(c, "id").and_then(Yaml::as_str) {
                out.push(id.to_string());
            }
            for sub in get(c, "subcategories")
                .and_then(Yaml::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(id) = get(sub, "id").and_then(Yaml::as_str) {
                    out.push(id.to_string());
                }
            }
        }
    }
    out
}

/// Parse one definition file; only `type: public` is supported.
fn load_def(path: &Path, id: &str) -> Result<Yaml, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{id}: {e}"))?;
    let def: Yaml = serde_saphyr::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("{id}: {e}"))?;
    if get(&def, "type").and_then(Yaml::as_str) != Some("public") {
        return Err(format!(
            "{id}: only `type: public` definitions are supported"
        ));
    }
    Ok(def)
}

/// One definition end to end: render path 0, fetch, extract, map to rows.
fn fetch_def(
    def: &Yaml,
    id: &str,
    keywords: &str,
    cat: &str,
    timeout_secs: u64,
) -> Result<Vec<crate::jackett::TorrentResult>, String> {
    let cfg = config_defaults(def);
    let cats = cat_ids(def, cat);
    let kw = crate::jackett::urlenc(keywords);
    let p = extract::render_path(def, 0, &cfg, &kw, &cats)
        .ok_or_else(|| format!("{id}: no search path"))?;
    let base = get(def, "links")
        .and_then(Yaml::as_array)
        .and_then(|l| l.first())
        .and_then(Yaml::as_str)
        .unwrap_or("")
        .trim_end_matches('/')
        .to_string();
    let url = if p.starts_with("http") {
        p
    } else {
        format!("{base}/{}", p.trim_start_matches('/'))
    };
    let url = append_inputs(def, url, &cfg, keywords, &cats, 0);
    let client = crate::jackett::shared_client();
    let mut req = client
        .get(&url)
        .timeout(std::time::Duration::from_secs(timeout_secs.clamp(1, 12)))
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) torrentx");
    if let Some(headers) = get(def, "search")
        .and_then(|s| get(s, "headers"))
        .and_then(Yaml::as_object)
    {
        for (k, v) in headers {
            let ctxv = tpl::Ctx {
                config: &cfg,
                keywords: &kw,
                categories: &cats,
                result: &std::collections::BTreeMap::new(),
                dot: None,
            };
            req = req.header(k, tpl::render(&extract::yz(v), &ctxv));
        }
    }
    let body = req
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.text())
        .map_err(|e| format!("{id}: {e}"))?;
    let name = get(def, "name").and_then(Yaml::as_str).unwrap_or(id);
    let rows = extract::extract(def, &body, &cfg, keywords, &cats);
    Ok(rows
        .iter()
        .filter_map(|f| extract::to_result(def, f, name, &base))
        .collect())
}

/// `search.inputs`: Jackett appends the rendered inputs as query parameters
/// (or form fields for POST). Most definitions carry the query only there
/// (`acgrip` `term`, `yts` `query_term`, torznab-style `t`/`q`), so ignoring
/// them returned 400s or unfiltered homepages. Values render with the raw
/// keywords and are URL-encoded; empty values are dropped.
fn append_inputs(
    def: &Yaml,
    url: String,
    cfg: &std::collections::BTreeMap<String, String>,
    keywords: &str,
    cats: &[String],
    path_idx: usize,
) -> String {
    // `search.inputs` plus the chosen path's own `inputs` (nyaasi puts `q` on
    // the path and f/c/s/o at search level); the path's entry wins.
    let search_inputs = get(def, "search")
        .and_then(|s| get(s, "inputs"))
        .and_then(Yaml::as_object);
    let path_inputs = get(def, "search")
        .and_then(|s| get(s, "paths"))
        .and_then(Yaml::as_array)
        .and_then(|p| p.get(path_idx))
        .and_then(|p| get(p, "inputs"))
        .and_then(Yaml::as_object);
    if search_inputs.is_none() && path_inputs.is_none() {
        return url;
    }
    let mut merged: Vec<(String, &Yaml)> = Vec::new();
    for m in [search_inputs, path_inputs].into_iter().flatten() {
        for (k, v) in m {
            match merged.iter_mut().find(|(mk, _)| mk == k) {
                Some(slot) => slot.1 = v,
                None => merged.push((k.clone(), v)),
            }
        }
    }
    if get(def, "search")
        .and_then(|s| get(s, "paths"))
        .and_then(Yaml::as_array)
        .and_then(|p| p.first())
        .and_then(|p| get(p, "method"))
        .and_then(Yaml::as_str)
        .is_some_and(|m| m.eq_ignore_ascii_case("post"))
    {
        // ponytail: POST inputs need the body/request side; no runnable
        // definition uses them yet, the audit would flag one that does.
        return url;
    }
    let empty = std::collections::BTreeMap::new();
    let ctx = tpl::Ctx {
        config: cfg,
        keywords,
        categories: cats,
        result: &empty,
        dot: None,
    };
    let parts: Vec<String> = merged
        .iter()
        .filter_map(|(k, v)| {
            let val = tpl::render(&extract::yz(v), &ctx);
            if val.is_empty() {
                return None;
            }
            // `$raw` is already a query fragment (`f[]=1&f[]=2&`), appended
            // verbatim rather than `name=value` + encode.
            Some(if k == "$raw" {
                val
            } else {
                format!("{k}={}", crate::jackett::urlenc(&val))
            })
        })
        .collect();
    if parts.is_empty() {
        url
    } else {
        format!(
            "{url}{}{}",
            if url.contains('?') { '&' } else { '?' },
            parts.join("&")
        )
    }
}

/// `--cardigann <id>`: one definition, live.
pub fn search_one(
    id: &str,
    keywords: &str,
    cat: &str,
) -> Result<Vec<crate::jackett::TorrentResult>, String> {
    let path = defs_dir().join(format!("{id}.yml"));
    if !path.exists() {
        sync_defs(false)?;
    }
    let def = load_def(&path, id)?;
    fetch_def(&def, id, keywords, cat, 20)
}

/// Ids of the definitions whose audit is clean (nothing unsupported).
fn runnable_ids(dir: &Path) -> Vec<String> {
    let a = audit_dir(dir);
    a.defs
        .into_iter()
        .filter(|d| d.unsupported.is_empty())
        .map(|d| d.id)
        .collect()
}

/// The `cardigann` meta-source: every runnable public definition, fanned out
/// 8 at a time, one source id in the picker. A definition that errors is
/// skipped; the source only fails when *none* of them answered.
///
/// `ponytail:` the category is applied locally via `matches_cat` (Jackett's
/// `Movies/HD` label is rewritten to `Movies / HD` first) because the
/// per-definition category params differ; a def with no mapped category only
/// shows under All.
pub fn search_all(
    keywords: &str,
    cat: &str,
    timeout_secs: u64,
) -> Result<Vec<crate::jackett::TorrentResult>, String> {
    sync_defs(false)?;
    let dir = defs_dir();
    let ids = runnable_ids(&dir);
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let per = ids.len().div_ceil(12).max(1);
    let dir = &dir;
    let results: Vec<Result<Vec<crate::jackett::TorrentResult>, String>> =
        std::thread::scope(|s| {
            let handles: Vec<_> = ids
                .chunks(per)
                .map(|chunk| {
                    s.spawn(
                        move || -> Vec<Result<Vec<crate::jackett::TorrentResult>, String>> {
                            chunk
                                .iter()
                                .map(|id| {
                                    load_def(&dir.join(format!("{id}.yml")), id).and_then(|def| {
                                        fetch_def(&def, id, keywords, cat, timeout_secs)
                                    })
                                })
                                .collect()
                        },
                    )
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| {
                    h.join()
                        .unwrap_or_else(|_| vec![Err("cardigann worker panicked".into())])
                })
                .collect()
        });
    let mut rows = Vec::new();
    let mut failures = Vec::new();
    for r in results {
        match r {
            Ok(mut rr) => rows.append(&mut rr),
            Err(e) => failures.push(e),
        }
    }
    eprintln!(
        "cardigann: {} definitions, {} answered, {} failed",
        ids.len(),
        ids.len() - failures.len(),
        failures.len()
    );
    for f in &failures {
        eprintln!(
            "cardigann failed: {}",
            f.replace(['\n', '\r'], " ")
                .chars()
                .take(200)
                .collect::<String>()
        );
    }
    if rows.is_empty() && !failures.is_empty() {
        return Err(format!(
            "{} definitions failed, first: {}",
            failures.len(),
            failures[0]
        ));
    }
    if cat != "All" {
        rows.retain(|r| {
            let desc = r
                .category_desc
                .as_deref()
                .map(|d| d.replacen('/', " / ", 1));
            crate::sources::matches_cat(cat, desc.as_deref())
        });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audit_text(y: &str) -> Vec<String> {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tx-cg-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("x.yml"), y).unwrap();
        let a = audit_dir(&dir);
        let _ = fs::remove_dir_all(&dir);
        a.defs
            .into_iter()
            .next()
            .map(|d| d.unsupported)
            .unwrap_or_default()
    }

    #[test]
    fn flags_unknown_templates_and_filters_but_not_variables() {
        let u = audit_text(
            "id: x\ntype: public\nsearch:\n  paths:\n    - path: '{{ if and (.Keywords) (eq .Config.sort .False) }}a{{ else }}b{{ end }}'\n  rows:\n    selector: '{{ join .Categories \",\" }}'\n  fields:\n    title:\n      selector: a\n      filters:\n        - name: re_replace\n          args: ['a', 'b']\n        - name: frobnicate\n        - name: info_flaresolverr\n",
        );
        assert_eq!(
            u,
            vec!["filter:frobnicate".to_string(), "flaresolverr".to_string()]
        );
    }

    #[test]
    fn range_and_re_replace_templates_are_supported() {
        let u = audit_text(
            "id: x\ntype: public\nsearch:\n  paths:\n    - path: '{{ range .Categories }}{{.}}{{ end }}{{ re_replace .K \"a\" \"b\" }}'\n",
        );
        assert!(u.is_empty(), "{u:?}");
    }

    #[test]
    fn raw_input_fragment_is_appended_verbatim() {
        let def: Yaml = serde_saphyr::from_str(
            r#"
id: t
type: public
search:
  paths:
    - path: index.php
  inputs:
    $raw: "{{ range .Categories }}f[]={{.}}&{{end}}"
    o: "desc"
  rows:
    selector: tr
  fields:
    title:
      selector: a
"#,
        )
        .unwrap();
        let cfg = std::collections::BTreeMap::new();
        let cats = vec!["1".to_string(), "42".to_string()];
        let url = append_inputs(&def, "https://x/".into(), &cfg, "matrix", &cats, 0);
        assert_eq!(url, "https://x/?f[]=1&f[]=42&&o=desc");
    }

    #[test]
    fn path_inputs_override_search_level_inputs() {
        let def: Yaml = serde_saphyr::from_str(
            r#"
id: t
type: public
search:
  paths:
    - path: /
      inputs:
        q: "{{ .Keywords }}"
  inputs:
    f: "0"
    q: "ignored"
  rows:
    selector: tr
  fields:
    title:
      selector: a
"#,
        )
        .unwrap();
        let cfg = std::collections::BTreeMap::new();
        let url = append_inputs(&def, "https://x/".into(), &cfg, "matrix", &[], 0);
        assert_eq!(url, "https://x/?f=0&q=matrix");
    }

    #[test]
    fn runnable_ids_skips_a_blocked_definition() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cardigann");
        assert_eq!(
            runnable_ids(&dir),
            vec!["thepiratebay".to_string(), "yts".to_string()]
        );
    }

    #[test]
    fn jackett_category_labels_survive_matches_cat() {
        let keep = |cat: &str, label: &str| {
            let d = label.replacen('/', " / ", 1);
            crate::sources::matches_cat(cat, Some(&d))
        };
        assert!(keep("Movies", "Movies/HD"));
        assert!(keep("TV", "TV/HD"));
        assert!(keep("PC Games", "PC/Games"));
        assert!(keep("Software", "PC/Other"));
        assert!(!keep("TV", "Movies/HD"));
    }

    #[test]
    fn fixture_1337x_audit_is_pinned() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cardigann");
        let a = audit_dir(&dir);
        assert_eq!(a.public, 3, "{:?}", a.errors);
        let by_id = |id: &str| -> Vec<String> {
            a.defs
                .iter()
                .find(|d| d.id == id)
                .map(|d| d.unsupported.clone())
                .unwrap_or_default()
        };
        // Parsing subset covers every filter 1337x uses; only the Cloudflare
        // marker (FlareSolverr) blocks a live request.
        assert_eq!(
            by_id("1337x"),
            vec!["flaresolverr".to_string()],
            "1337x audit changed"
        );
        assert!(
            by_id("thepiratebay").is_empty(),
            "thepiratebay is the runnable smoke target"
        );
    }
}
