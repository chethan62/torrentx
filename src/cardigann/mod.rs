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
    if SUPPORTED_FILTERS.contains(&name) || name == "info_flaresolverr" {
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
        // FlareSolverr-backed definitions run through the solver now.
        "info_flaresolverr" => {}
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

/// Definition file for an id. A few ids differ in case from their file name
/// (`aniRena` → `anirena.yml`), so fall back to a case-insensitive match.
fn def_path(dir: &Path, id: &str) -> PathBuf {
    let exact = dir.join(format!("{id}.yml"));
    if exact.exists() {
        return exact;
    }
    fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(&format!("{id}.yml")))
        })
        .unwrap_or(exact)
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
/// `--flaresolverr <url>` override; otherwise `Config::flaresolverr_url`.
static FS_OVERRIDE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn set_flaresolverr_override(url: &str) {
    let _ = FS_OVERRIDE.set(url.to_string());
}

fn fs_url() -> String {
    FS_OVERRIDE
        .get()
        .cloned()
        .unwrap_or_else(|| crate::config::load_cfg().flaresolverr_url)
}

/// Direct GET with the browser user agent; the error text keeps the HTTP
/// status so the caller can tell a 403 from a dead host.
fn direct_get(
    url: &str,
    hdrs: &[(String, String)],
    timeout_secs: u64,
) -> Result<(u16, String), String> {
    let mut req = crate::jackett::shared_client()
        .get(url)
        .timeout(std::time::Duration::from_secs(timeout_secs.clamp(1, 12)))
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) torrentx");
    for (k, v) in hdrs {
        req = req.header(k, v);
    }
    let resp = req.send().map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    // The body matters on 403 too: a Cloudflare interstitial is recognisable
    // and solvable even when the definition did not declare `info_flaresolverr`.
    let body = resp.text().map_err(|e| e.to_string())?;
    Ok((status, body))
}

/// FlareSolverr fallback, or an error that says what to configure.
fn flare_or_err(
    id: &str,
    fs_url: &str,
    url: &str,
    timeout_secs: u64,
    reason: &str,
) -> Result<String, String> {
    if fs_url.trim().is_empty() {
        return Err(format!("{reason} (set flaresolverr_url)"));
    }
    let solved = flare_get(fs_url.trim(), url, timeout_secs)
        .map_err(|e| format!("{id}: {e} [direct: {reason}]"))?;
    if looks_like_browser_error(&solved) {
        return Err(format!(
            "{id}: flaresolverr got a browser error page [{reason}]"
        ));
    }
    Ok(solved)
}

/// Chrome's own error page (ERR_ADDRESS_UNREACHABLE etc.) comes back from
/// FlareSolverr as a `status: ok` 200 — treat it as a failure so the link
/// fallback moves on and the caller gets an error instead of zero rows.
fn looks_like_browser_error(body: &str) -> bool {
    body.contains("class=\"neterror\"")
        || (body.contains("error-code") && body.len() < 300_000 && !body.contains("<item"))
        // Cloudflare's own "Access denied" page (1020): the solver solved the
        // challenge but the WAF refuses this IP — an error, not 0 rows.
        || (body.contains("used Cloudflare to restrict access") && body.len() < 100_000)
}

fn looks_like_challenge(body: &str) -> bool {
    const MARKERS: &[&str] = &[
        "<title>Just a moment",
        "cf-chl",
        "cf_chl_opt",
        "Attention Required! | Cloudflare",
        "Checking your browser before accessing",
    ];
    MARKERS.iter().any(|m| body.contains(m))
}

/// Does the definition ask for FlareSolverr (settings input or filter marker)?
fn needs_flaresolverr(def: &Yaml) -> bool {
    fn walk(v: &Yaml) -> bool {
        match v {
            Yaml::String(s) => s == "info_flaresolverr",
            Yaml::Array(a) => a.iter().any(walk),
            Yaml::Object(m) => m.values().any(walk),
            _ => false,
        }
    }
    walk(def)
}

/// FlareSolverr serialises one browser per request; firing a dozen from the
/// meta-source at once would spawn a dozen Chromes. One at a time.
static FS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// POST `request.get` to FlareSolverr and return the solved page HTML.
/// `ponytail:` a fresh solver call per challenged fetch (no cookie jar reuse);
/// the Cardigann path makes one request per definition, so a jar buys nothing.
fn flare_get(fs_url: &str, url: &str, timeout_secs: u64) -> Result<String, String> {
    let _serial = FS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let body = serde_json::json!({
        "cmd": "request.get",
        "url": url,
        "maxTimeout": timeout_secs.max(5) * 1000,
    });
    let resp = crate::jackett::shared_client()
        .post(format!("{}/v1", fs_url.trim_end_matches('/')))
        .timeout(std::time::Duration::from_secs(timeout_secs.max(10) + 5))
        .json(&body)
        .send()
        .map_err(|e| format!("flaresolverr: {e}"))?;
    let text = resp.text().map_err(|e| format!("flaresolverr: {e}"))?;
    let v: Yaml = serde_json::from_str(&text).map_err(|e| format!("flaresolverr: {e}"))?;
    if v.get("status").and_then(Yaml::as_str) != Some("ok") {
        let msg = v
            .get("message")
            .and_then(Yaml::as_str)
            .unwrap_or("no message");
        return Err(format!("flaresolverr: {msg}"));
    }
    v.get("solution")
        .and_then(|s| s.get("response"))
        .and_then(Yaml::as_str)
        .map(str::to_string)
        .ok_or_else(|| "flaresolverr: missing solution.response".to_string())
}

/// GET the site root first so its session cookie is set, then the search URL
/// with that cookie and a Referer — sites like vsthouse answer 403/302 to a
/// cold search but 200 once primed.
fn direct_get_primed(
    prime_url: &str,
    url: &str,
    hdrs: &[(String, String)],
    timeout_secs: u64,
) -> Result<(u16, String), String> {
    let jar = std::sync::Arc::new(reqwest::cookie::Jar::default());
    let client = crate::client_builder()
        .cookie_provider(jar)
        .build()
        .map_err(|e| e.to_string())?;
    let budget = std::time::Duration::from_secs(timeout_secs.clamp(1, 12));
    let ua = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
    let _ = client
        .get(prime_url)
        .timeout(budget)
        .header("User-Agent", ua)
        .send();
    let mut req = client
        .get(url)
        .timeout(budget)
        .header("User-Agent", ua)
        .header("Referer", prime_url);
    for (k, v) in hdrs {
        req = req.header(k, v);
    }
    let resp = req.send().map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    Ok((status, resp.text().map_err(|e| e.to_string())?))
}

fn fetch_once(
    def: &Yaml,
    id: &str,
    url: &str,
    prime_url: &str,
    hdrs: &[(String, String)],
    timeout_secs: u64,
    fs_url: &str,
) -> Result<String, String> {
    match direct_get(url, hdrs, timeout_secs) {
        Ok((s, b)) if (200..300).contains(&s) && !looks_like_challenge(&b) => Ok(b),
        Ok((s, b)) => {
            let challenge = looks_like_challenge(&b);
            if !challenge && !needs_flaresolverr(def) {
                if !prime_url.is_empty()
                    && let Ok((ps, pb)) = direct_get_primed(prime_url, url, hdrs, timeout_secs)
                    && (200..300).contains(&ps)
                    && !looks_like_challenge(&pb)
                {
                    return Ok(pb);
                }
                return Err(format!("{id}: HTTP {s}"));
            }
            // A challenge page is solvable for any definition (magnetcat,
            // tokyotosho, xxxtor, skidrowrepack, animetosho never declare the
            // marker but serve Cloudflare); the marker also covers plain 403s
            // and connection failures.
            let reason = if challenge {
                format!("{id}: HTTP {s} Cloudflare challenge")
            } else {
                format!("{id}: HTTP {s}")
            };
            flare_or_err(id, fs_url, url, timeout_secs, &reason)
        }
        Err(e) => {
            if !needs_flaresolverr(def) {
                return Err(format!("{id}: {e}"));
            }
            flare_or_err(id, fs_url, url, timeout_secs, &format!("{id}: {e}"))
        }
    }
}

/// 52bt's mirrors are hardcoded in the definition and stale by design: the
/// address page (`52btbt.icu`) computes an 8-char subdomain per 30-minute slot
/// in inlined JS — FNV-1a 32 of `"{salt}|{domain}|{slot}|{index}"` seeded into
/// an xorshift32 picking from `[a-z0-9]`. Reproduce it here so a search hits
/// the live host.
fn seeded_code(seed: &str, len: usize) -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut h: u32 = 2166136261;
    for b in seed.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    let mut state = if h == 0 { 1 } else { h };
    let mut out = String::with_capacity(len);
    for _ in 0..len {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        out.push(ALPHABET[(state % ALPHABET.len() as u32) as usize] as char);
    }
    out
}

/// Parse the address page's `CONFIG={domains:[...],intervalMinutes,codeLength,salt}`.
fn address_page_config(page: &str) -> Option<(Vec<String>, u64, usize, String)> {
    if !page.contains("getSlot") || !page.contains("seededCode") {
        return None;
    }
    let grab = |re: &str| -> Option<String> {
        regex::Regex::new(re)
            .ok()?
            .captures(page)?
            .get(1)
            .map(|m| m.as_str().to_string())
    };
    let domains: Vec<String> = grab(r#"domains:\s*\[([^\]]*)\]"#)?
        .split(',')
        .filter_map(|d| {
            let d = d
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_ascii_lowercase();
            (!d.is_empty()).then_some(d)
        })
        .collect();
    if domains.is_empty() {
        return None;
    }
    let interval: u64 = grab(r#"intervalMinutes:\s*(\d+)"#)?.parse().ok()?;
    let len: usize = grab(r#"codeLength:\s*(\d+)"#)?.parse().ok()?;
    let salt = grab(r#"salt:\s*"([^"]*)""#)?;
    Some((domains, interval, len, salt))
}

/// `https://code.domain` hosts for the slot `now_ms` falls in.
fn rotating_hosts(
    domains: &[String],
    interval_min: u64,
    len: usize,
    salt: &str,
    now_ms: u64,
) -> Vec<String> {
    let slot = now_ms / (interval_min.max(1) * 60_000);
    domains
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let code = seeded_code(&format!("{salt}|{d}|{slot}|{i}"), len);
            format!("{code}.{d}")
        })
        .collect()
}

/// Bases for 52bt: the live rotating hosts first, then the definition's links.
fn bases_52bt(links: &[String], timeout_secs: u64, now_ms: u64) -> Vec<String> {
    let portal = links
        .iter()
        .find(|l| l.contains("52btbt"))
        .cloned()
        .unwrap_or_else(|| "https://www.52btbt.icu".to_string());
    let page = direct_get(&portal, &[], timeout_secs)
        .ok()
        .filter(|(s, _)| (200..300).contains(s))
        .map(|(_, b)| b);
    // Fallback domains come from the definition's own stale links
    // (`4gyma85b.529075.xyz` -> `529075.xyz`), never the portal itself.
    let derived: Vec<String> = links
        .iter()
        .filter_map(|l| {
            let h = l
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .split('/')
                .next()?;
            if h.contains("btbt") {
                return None;
            }
            h.split_once('.').map(|(_, rest)| rest.to_string())
        })
        .collect();
    let mut seen: Vec<String> = Vec::new();
    let mut derived: Vec<String> = derived;
    derived.retain(|d| {
        if seen.contains(d) {
            false
        } else {
            seen.push(d.clone());
            true
        }
    });
    let (domains, interval, len, salt) = address_page_config(page.as_deref().unwrap_or(""))
        .unwrap_or((derived, 30, 8, "address-page-2026".to_string()));
    let mut hosts: Vec<String> = rotating_hosts(&domains, interval, len, &salt, now_ms)
        .into_iter()
        .map(|h| format!("https://{h}"))
        .collect();
    hosts.extend(links.iter().cloned());
    hosts
}

fn fetch_def(
    def: &Yaml,
    id: &str,
    keywords: &str,
    cat: &str,
    timeout_secs: u64,
    fs_url: &str,
) -> Result<Vec<crate::jackett::TorrentResult>, String> {
    let cfg = config_defaults(def);
    let cats = cat_ids(def, cat);
    let kw = crate::jackett::urlenc(keywords);
    let p = extract::render_path(def, 0, &cfg, &kw, &cats)
        .ok_or_else(|| format!("{id}: no search path"))?;
    let mut hdrs: Vec<(String, String)> = Vec::new();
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
            hdrs.push((k.clone(), tpl::render(&extract::yz(v), &ctxv)));
        }
    }
    let links: Vec<String> = get(def, "links")
        .and_then(Yaml::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|l| l.as_str().map(|s| s.trim_end_matches('/').to_string()))
                .collect()
        })
        .unwrap_or_default();
    // A relative search path is tried against every declared link in order:
    // 1337x's first host is IPv6-pinned and unreachable right now while its
    // second link answers through the solver. An absolute path cannot swap.
    let bases: Vec<String> = if p.starts_with("http") || links.is_empty() {
        vec![String::new()]
    } else {
        links.clone()
    };
    let bases = if id == "52bt" {
        bases_52bt(&bases, timeout_secs, now_secs().saturating_mul(1000))
    } else {
        bases
    };
    let mut last_err = format!("{id}: no link answered");
    for b in &bases {
        let url = if p.starts_with("http") {
            p.clone()
        } else {
            format!("{b}/{}", p.trim_start_matches('/'))
        };
        let url = append_inputs(def, url, &cfg, keywords, &cats, 0);
        let prime = links.first().cloned().unwrap_or_default();
        match fetch_once(def, id, &url, &prime, &hdrs, timeout_secs, fs_url) {
            Ok(body) => {
                let base = if b.is_empty() {
                    links.first().cloned().unwrap_or_default()
                } else {
                    b.clone()
                };
                let name = get(def, "name").and_then(Yaml::as_str).unwrap_or(id);
                let rows = extract::extract(def, &body, &cfg, keywords, &cats);
                return Ok(rows
                    .iter()
                    .filter_map(|f| extract::to_result(def, f, name, &base))
                    .collect());
            }
            // Report the primary link's failure; a trailing mirror's
            // "unreachable" says nothing about why the definition is down.
            Err(e) => {
                if last_err.ends_with("no link answered") {
                    last_err = e;
                }
            }
        }
    }
    Err(last_err)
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
    let path = def_path(&defs_dir(), id);
    if !path.exists() {
        sync_defs(false)?;
    }
    let def = load_def(&path, id)?;
    let fs_url = fs_url();
    fetch_def(&def, id, keywords, cat, 20, &fs_url)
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
    let fs_url = fs_url();
    let results: Vec<Result<Vec<crate::jackett::TorrentResult>, String>> =
        std::thread::scope(|s| {
            let handles: Vec<_> = ids
                .chunks(per)
                .map(|chunk| {
                    let fs_url = fs_url.clone();
                    s.spawn(
                        move || -> Vec<Result<Vec<crate::jackett::TorrentResult>, String>> {
                            chunk
                                .iter()
                                .map(|id| {
                                    load_def(&def_path(dir, id), id).and_then(|def| {
                                        fetch_def(&def, id, keywords, cat, timeout_secs, &fs_url)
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
        assert_eq!(u, vec!["filter:frobnicate".to_string()]);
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
    fn flaresolverr_fallback_solves_a_challenged_definition() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let fs_url = format!("http://{}", l.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let seen2 = seen.clone();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { break };
                let mut buf = [0u8; 8192];
                let n = c.read(&mut buf).unwrap_or(0);
                *seen2.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).into_owned();
                let body = serde_json::json!({
                    "status": "ok",
                    "solution": {"response": "<html><body><table><tr><td><a href=\"/torrent/1\">Solved Title</a></td></tr></table></body></html>"}
                })
                .to_string();
                let _ = write!(
                    c,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
            }
        });
        let def: Yaml = serde_saphyr::from_str(
            r#"
id: t
type: public
links:
  - https://example.test/
settings:
  - name: info_flaresolverr
    type: info_flaresolverr
search:
  paths:
    - path: "http://127.0.0.1:1/?q={{ .Keywords }}"
  rows:
    selector: tr
  fields:
    title:
      selector: a
    details:
      selector: a
      attribute: href
"#,
        )
        .unwrap();
        assert!(needs_flaresolverr(&def));
        // No solver configured: surface the direct failure and say what to set.
        let err = fetch_def(&def, "t", "x", "All", 3, "").unwrap_err();
        assert!(err.contains("flaresolverr_url"), "{err}");
        // With a solver: the solved HTML is extracted.
        let rows = fetch_def(&def, "t", "x", "All", 3, &fs_url).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Solved Title");
        let req = seen.lock().unwrap().clone();
        assert!(req.contains("request.get"), "{req}");
        assert!(req.contains("127.0.0.1:1"), "{req}");
        // A definition without the marker never consults the solver.
        let plain = serde_saphyr::from_str::<Yaml>(
            "id: p\ntype: public\nsearch:\n  paths:\n    - path: \"http://127.0.0.1:1/\"\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n",
        )
        .unwrap();
        assert!(!needs_flaresolverr(&plain));
    }

    #[test]
    fn cloudflare_challenge_page_triggers_solver_without_marker() {
        use std::io::{Read, Write};

        fn serve(status: &'static str, body: String) -> String {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", l.local_addr().unwrap());
            std::thread::spawn(move || {
                for c in l.incoming() {
                    let Ok(mut c) = c else { break };
                    let mut buf = [0u8; 8192];
                    let _ = c.read(&mut buf);
                    let _ = write!(
                        c,
                        "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
            });
            url
        }
        let challenged = serve(
            "403 Forbidden",
            "<html><title>Just a moment...</title><body>cf-chl</body></html>".into(),
        );
        let fs = serve(
            "200 OK",
            serde_json::json!({
                "status": "ok",
                "solution": {"response": "<html><table><tr><td><a href=\"/t/1\">Solved Unmarked</a></td></tr></table></html>"}
            })
            .to_string(),
        );
        let def: Yaml = serde_saphyr::from_str(&format!(
            "id: u\ntype: public\nlinks:\n  - https://example.test/\nsearch:\n  paths:\n    - path: \"{challenged}/search\"\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n"
        ))
        .unwrap();
        assert!(!needs_flaresolverr(&def));
        let err = fetch_def(&def, "u", "x", "All", 3, "").unwrap_err();
        assert!(
            err.contains("Cloudflare challenge") && err.contains("flaresolverr_url"),
            "{err}"
        );
        let rows = fetch_def(&def, "u", "x", "All", 3, &fs).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Solved Unmarked");
    }

    #[test]
    fn def_path_falls_back_to_case_insensitive_file_name() {
        let d = std::env::temp_dir().join(format!("tx-defpath-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("anirena.yml"), "id: aniRena\ntype: public\n").unwrap();
        assert!(def_path(&d, "aniRena").ends_with("anirena.yml"));
        assert!(def_path(&d, "missing").ends_with("missing.yml"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn relative_path_falls_back_to_the_next_link() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let ok = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { break };
                let mut buf = [0u8; 8192];
                let _ = c.read(&mut buf);
                let body =
                    "<table><tr><td><a href=\"/t/9\">Second Link Title</a></td></tr></table>";
                let _ = write!(
                    c,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let def: Yaml = serde_saphyr::from_str(&format!(
            "id: l\ntype: public\nlinks:\n  - http://127.0.0.1:1/\n  - {ok}/\nsearch:\n  paths:\n    - path: search/{{{{ .Keywords }}}}\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n    details:\n      selector: a\n      attribute: href\n"
        ))
        .unwrap();
        let rows = fetch_def(&def, "l", "ubuntu", "All", 3, "").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Second Link Title");
        // Details resolve against the link that answered, not links[0].
        assert!(
            rows[0].details.as_deref().unwrap().starts_with(&ok),
            "{:?}",
            rows[0].details
        );
    }

    #[test]
    fn cold_403_is_retried_with_a_cookie_primed_session() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { break };
                let mut buf = [0u8; 8192];
                let n = c.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
                if path == "/" {
                    let _ = write!(
                        c,
                        "HTTP/1.1 200 OK\r\nSet-Cookie: sid=ok; Path=/\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi"
                    );
                } else if req.to_lowercase().contains("cookie: sid=ok") {
                    let body = "<table><tr><td><a href=\"/t/1\">Primed Title</a></td></tr></table>";
                    let _ = write!(
                        c,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                } else {
                    let body = "<title>403 - Search from the site's pages</title>";
                    let _ = write!(
                        c,
                        "HTTP/1.1 403 Forbidden\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
            }
        });
        let def: Yaml = serde_saphyr::from_str(&format!(
            "id: v\ntype: public\nlinks:\n  - {base}/\nsearch:\n  paths:\n    - path: search\n  inputs:\n    q: \"{{{{ .Keywords }}}}\"\n    m: load\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n"
        ))
        .unwrap();
        let rows = fetch_def(&def, "v", "ubuntu", "All", 3, "").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Primed Title");
    }

    #[test]
    fn address_page_rotating_subdomain_matches_the_page_js() {
        let page = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/cardigann/52bt-address-page.html"),
        )
        .unwrap();
        let (domains, interval, len, salt) = address_page_config(&page).unwrap();
        assert_eq!(domains, vec!["529075.xyz", "529076.xyz"]);
        assert_eq!((interval, len, salt.as_str()), (30, 8, "address-page-2026"));
        let hosts = rotating_hosts(&domains, interval, len, &salt, 1_766_400_000_000);
        // Computed by running the page's own seededCode() in node at slot 981333.
        assert_eq!(
            hosts,
            vec![
                "jyxczsz3.529075.xyz".to_string(),
                "zrq36cy7.529076.xyz".to_string()
            ]
        );
    }

    #[test]
    fn fixture_52bt_search_page_yields_rows() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cardigann");
        let yml = fs::read_to_string(dir.join("52bt.yml")).unwrap();
        let def: Yaml = serde_saphyr::from_str(yml.trim_start_matches('\u{feff}')).unwrap();
        let cfg = config_defaults(&def);
        let body = fs::read_to_string(dir.join("52bt-ubuntu.html")).unwrap();
        let rows = extract::extract(&def, &body, &cfg, "ubuntu", &[]);
        assert!(!rows.is_empty(), "52bt search page parsed to zero rows");
    }

    #[test]
    fn cloudflare_access_denied_page_is_a_failure() {
        let denied = "<title>Access denied | torrentbyte.cc used Cloudflare to restrict \
                      access | torrentbyte.cc | Cloudflare</title>";
        assert!(looks_like_browser_error(denied));
        assert!(!looks_like_browser_error("<title>ubuntu - 52BT</title>"));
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
            vec![
                "1337x".to_string(),
                "52bt".to_string(),
                "thepiratebay".to_string(),
                "yts".to_string()
            ]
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
        assert_eq!(a.public, 4, "{:?}", a.errors);
        let by_id = |id: &str| -> Vec<String> {
            a.defs
                .iter()
                .find(|d| d.id == id)
                .map(|d| d.unsupported.clone())
                .unwrap_or_default()
        };
        // 1337x's Cloudflare marker is handled by the FlareSolverr fallback now.
        assert!(
            by_id("1337x").is_empty(),
            "1337x audit changed: {:?}",
            by_id("1337x")
        );
        assert!(
            by_id("thepiratebay").is_empty(),
            "thepiratebay is the runnable smoke target"
        );
    }
}
