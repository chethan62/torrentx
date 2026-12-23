//! The Cardigann `search:` block: row selection plus field extraction with the
//! filter subset. Pure — the caller supplies the body, so a saved fixture is a
//! full test.
//!
//! Deliberate ceilings (`ponytail:`):
//! - `:contains(X)` / `:has(sel:contains(X))` are stripped from the CSS and
//!   checked against the element's own text; an uploader filter therefore
//!   matches any cell text, not just the `coll-5` cell.
//! - `dateparse` accepts both Go reference layouts and the .NET-style ones some
//!   definitions carry (`htt MMM. d`), converted token by token.
use super::tpl::{self, Ctx};
use crate::jackett::TorrentResult;
use serde_json::Value as Yaml;
use std::collections::BTreeMap;

pub type Fields = BTreeMap<String, String>;

fn get<'a>(v: &'a Yaml, key: &str) -> Option<&'a Yaml> {
    v.get(key)
}

pub fn yz(v: &Yaml) -> String {
    s(Some(v))
}

fn s(v: Option<&Yaml>) -> String {
    match v {
        Some(Yaml::String(t)) => t.clone(),
        Some(Yaml::Bool(b)) => b.to_string(),
        Some(Yaml::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn ctx<'a>(
    cfg: &'a BTreeMap<String, String>,
    keywords: &'a str,
    cats: &'a [String],
    result: &'a Fields,
) -> Ctx<'a> {
    Ctx {
        config: cfg,
        keywords,
        categories: cats,
        result,
        dot: None,
    }
}

/// Does the definition's first search path expect JSON?
/// `search.paths[0].response.type`: `json`, `xml` or (default) `html`.
pub fn response_type(def: &Yaml) -> &'static str {
    match get(def, "search")
        .and_then(|s| get(s, "paths"))
        .and_then(Yaml::as_array)
        .and_then(|p| p.first())
        .and_then(|p| get(p, "response"))
        .map(|r| s(get(r, "type")))
    {
        Some(t) if t == "json" => "json",
        Some(t) if t == "xml" => "xml",
        _ => "html",
    }
}

/// Render search path `idx` (query string included, URL-decoded keywords the
/// caller supplies already encoded if it needs that).
pub fn render_path(
    def: &Yaml,
    idx: usize,
    cfg: &BTreeMap<String, String>,
    keywords: &str,
    cats: &[String],
) -> Option<String> {
    let p = get(def, "search")?
        .get("paths")?
        .as_array()?
        .get(idx)?
        .get("path")?
        .as_str()?;
    let empty = Fields::new();
    Some(tpl::render(p, &ctx(cfg, keywords, cats, &empty)))
}

/// Run one definition's `search.fields` over a saved body.
pub fn extract(
    def: &Yaml,
    body: &str,
    cfg: &BTreeMap<String, String>,
    keywords: &str,
    cats: &[String],
) -> Vec<Fields> {
    let Some(search) = get(def, "search") else {
        return vec![];
    };
    let rows_raw = render_node(
        search,
        "rows",
        "selector",
        cfg,
        keywords,
        cats,
        &Fields::new(),
    );
    let rows = match response_type(def) {
        "json" => extract_json(search, body, &rows_raw, cfg, keywords, cats),
        "xml" => extract_xml(search, body, &rows_raw, cfg, keywords, cats),
        _ => extract_html(search, body, &rows_raw, cfg, keywords, cats),
    };
    // `search.rows.filters` (showrss: `andmatch`) run on each row's title and
    // drop the row when the filter empties it — the whole point of the filter.
    let Some(rfilters) = get(search, "rows").and_then(|r| get(r, "filters")) else {
        return rows;
    };
    rows.into_iter()
        .filter_map(|mut r| {
            let base = r.get("title").cloned().unwrap_or_default();
            let filtered = apply_filters(base.clone(), Some(rfilters), cfg, keywords, cats, &r);
            if filtered.is_empty() && !base.is_empty() {
                return None;
            }
            if !filtered.is_empty() {
                r.insert("title".into(), filtered);
            }
            Some(r)
        })
        .collect()
}

fn render_node(
    parent: &Yaml,
    node: &str,
    key: &str,
    cfg: &BTreeMap<String, String>,
    keywords: &str,
    cats: &[String],
    result: &Fields,
) -> String {
    let raw = s(get(get(parent, node).unwrap_or(&Yaml::Null), key));
    tpl::render(&raw, &ctx(cfg, keywords, cats, result))
}

// ─── HTML ────────────────────────────────────────────────────────────────────

/// Split `:contains(T)` / `:not(:contains(T))` / `:has(S:contains(T))` out of a
/// selector. Returns the CSS left to parse and the text constraints (`!T` =
/// must not contain).
///
/// `ponytail:` no nested parentheses inside a `:contains(...)` clause are
/// handled; the fixtures and the definitions audited so far have none.
fn split_contains(sel: &str) -> (String, Vec<String>) {
    let mut css = String::new();
    let mut need = Vec::new();
    let mut rest = sel.to_string();
    while let Some(i) = rest.find(":contains(") {
        let before = rest[..i].to_string();
        let after = rest[i + ":contains(".len()..].to_string();
        let Some(end) = after.find(')') else {
            break;
        };
        let raw = after[..end].trim();
        // Selector quoting is double quotes; a lone `'` is content (`:contains("'")`).
        let text = raw
            .strip_prefix('"')
            .and_then(|t| t.strip_suffix('"'))
            .unwrap_or(raw)
            .to_string();
        // Which group is this clause inside? The nearest `(` decides.
        let open = before.rfind('(');
        let group = open.map(|p| before[..p].trim_end());
        let in_has = group.is_some_and(|g| g.ends_with(":has"));
        let in_not = group.is_some_and(|g| g.ends_with(":not"));
        let tail = &after[end + 1..]; // starts with the `)` closing :contains
        let tail = tail.strip_prefix(')').unwrap_or(tail);
        let group_start = || {
            let g = before[..open.unwrap()].trim_end();
            g.len() - if in_has { ":has".len() } else { ":not".len() }
        };
        if in_has || in_not {
            css.push_str(before[..group_start()].trim_end());
            need.push(if in_has { text } else { format!("!{text}") });
            rest = tail.strip_prefix(')').unwrap_or(tail).to_string();
        } else {
            css.push_str(&before);
            need.push(text);
            rest = tail.to_string();
        }
    }
    css.push_str(&rest);
    (css.trim().to_string(), need)
}

fn passes(el: &scraper::ElementRef, need: &[String]) -> bool {
    let text: String = el.text().collect::<Vec<_>>().join(" ");
    need.iter().all(|n| match n.strip_prefix('!') {
        Some(x) => !text.contains(x),
        None => text.contains(n.as_str()),
    })
}

fn el_text(el: &scraper::ElementRef) -> String {
    el.text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Element text with every descendant matching `skip` dropped (`field.remove`).
fn text_excluding(el: &scraper::ElementRef, skip: Option<&scraper::Selector>) -> String {
    fn walk(el: &scraper::ElementRef, skip: Option<&scraper::Selector>, out: &mut String) {
        for c in el.children() {
            if let Some(e) = scraper::ElementRef::wrap(c) {
                if skip.is_some_and(|s| s.matches(&e)) {
                    continue;
                }
                walk(&e, skip, out);
            } else if let scraper::Node::Text(t) = c.value() {
                out.push_str(&t.text);
            }
        }
    }
    let mut raw = String::new();
    walk(el, skip, &mut raw);
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_html(
    search: &Yaml,
    body: &str,
    rows_sel: &str,
    cfg: &BTreeMap<String, String>,
    keywords: &str,
    cats: &[String],
) -> Vec<Fields> {
    let doc = scraper::Html::parse_document(body);
    let (css, need) = split_contains(rows_sel);
    let Ok(sel) = scraper::Selector::parse(&css) else {
        return vec![];
    };
    let fields_spec = get(search, "fields");
    doc.select(&sel)
        .filter(|el| passes(el, &need))
        .map(|row| {
            let mut out = Fields::new();
            let Some(spec) = fields_spec.and_then(Yaml::as_object) else {
                return out;
            };
            for (name, f) in spec {
                let mut val = if get(f, "text").is_some() {
                    let raw = s(get(f, "text"));
                    tpl::render(&raw, &ctx(cfg, keywords, cats, &out))
                } else {
                    let raw_sel = s(get(f, "selector"));
                    let rendered = tpl::render(&raw_sel, &ctx(cfg, keywords, cats, &out));
                    let (fcss, fneed) = split_contains(&rendered);
                    scraper::Selector::parse(&fcss)
                        .ok()
                        .and_then(|fsel| row.select(&fsel).find(|e| passes(e, &fneed)))
                        .map(|el| match get(f, "attribute").and_then(Yaml::as_str) {
                            Some(a) => el.value().attr(a).unwrap_or("").to_string(),
                            None => match get(f, "remove") {
                                // `remove: <selector>`: take the text without the
                                // matching descendants (0magnet's title `<a>` has a
                                // `<p>` sibling inside).
                                Some(r) => {
                                    let raw =
                                        tpl::render(&s(Some(r)), &ctx(cfg, keywords, cats, &out));
                                    let skip =
                                        scraper::Selector::parse(&split_contains(&raw).0).ok();
                                    text_excluding(&el, skip.as_ref())
                                }
                                None => el_text(&el),
                            },
                        })
                        .unwrap_or_default()
                };
                val = apply_filters(val, get(f, "filters"), cfg, keywords, cats, &out);
                if val.is_empty()
                    && let Some(d) = get(f, "default")
                {
                    val = tpl::render(&s(Some(d)), &ctx(cfg, keywords, cats, &out));
                }
                val = apply_case(val, get(f, "case"));
                out.insert(name.clone(), val);
            }
            out
        })
        .collect()
}

// ─── JSON ────────────────────────────────────────────────────────────────────

/// Minimal JSONPath: `$` (root), `.key`, `[n]`. Rows are the result's elements
/// when it is an array.
fn jwalk<'a>(root: &'a Yaml, path: &str) -> Option<&'a Yaml> {
    let p = path.trim().trim_start_matches('$');
    let mut cur = root;
    let mut rest = p;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('.') {
            let end = r.find(['.', '[']).unwrap_or(r.len());
            cur = cur.get(&r[..end])?;
            rest = &r[end..];
        } else if let Some(r) = rest.strip_prefix('[') {
            let end = r.find(']')?;
            let idx: usize = r[..end].parse().ok()?;
            cur = cur.as_array()?.get(idx)?;
            rest = &r[end + 1..];
        } else {
            // Bare key (field selectors in the JSON engine are plain names).
            let end = rest.find(['.', '[']).unwrap_or(rest.len());
            cur = cur.get(&rest[..end])?;
            rest = &rest[end..];
        }
    }
    Some(cur)
}

/// Field lookup with `..` = the parent object a flattened row came from.
fn jget<'a>(row: &'a Yaml, parent: Option<&'a Yaml>, sel: &str) -> Option<&'a Yaml> {
    if let Some(rest) = sel.strip_prefix("..") {
        let rest = rest.strip_prefix('.').unwrap_or(rest);
        let base = parent?;
        return if rest.is_empty() {
            Some(base)
        } else {
            jwalk(base, rest)
        };
    }
    jwalk(row, sel)
}

fn json_text(v: &Yaml) -> String {
    match v {
        Yaml::String(t) => t.clone(),
        Yaml::Number(n) => n.to_string(),
        Yaml::Bool(b) => b.to_string(),
        Yaml::Null => String::new(),
        other => other.to_string(),
    }
}

fn extract_json(
    search: &Yaml,
    body: &str,
    rows_sel: &str,
    cfg: &BTreeMap<String, String>,
    keywords: &str,
    cats: &[String],
) -> Vec<Fields> {
    let Ok(root) = serde_json::from_str::<Yaml>(body) else {
        return vec![];
    };
    let rows_node = get(search, "rows");
    let rows_attr = rows_node
        .and_then(|r| get(r, "attribute"))
        .and_then(Yaml::as_str);
    let multiple = rows_node
        .and_then(|r| get(r, "multiple"))
        .and_then(Yaml::as_bool)
        .unwrap_or(false);
    let base_rows: Vec<&Yaml> = match jwalk(&root, rows_sel) {
        Some(Yaml::Array(a)) => a.iter().collect(),
        Some(other) if !other.is_null() => vec![other],
        _ => return vec![],
    };
    // `rows.attribute` picks a nested field per element; `multiple: true`
    // flattens its array into one row per item (yts: data.movies ->
    // movies[].torrents[]), each row keeping the outer object as its `..`
    // parent for fields like `..title_long`.
    let mut rows: Vec<(&Yaml, Option<&Yaml>)> = Vec::new();
    match rows_attr {
        Some(attr) => {
            for el in base_rows {
                let Some(sub) = el.get(attr) else { continue };
                if multiple {
                    for it in sub.as_array().into_iter().flatten() {
                        rows.push((it, Some(el)));
                    }
                } else if !sub.is_null() {
                    rows.push((sub, Some(el)));
                }
            }
        }
        None => rows = base_rows.into_iter().map(|r| (r, None)).collect(),
    }
    let Some(spec) = get(search, "fields").and_then(Yaml::as_object) else {
        return vec![];
    };
    rows.into_iter()
        .map(|(row, parent)| {
            let mut out = Fields::new();
            for (name, f) in spec {
                let mut val = if get(f, "text").is_some() {
                    tpl::render(&s(get(f, "text")), &ctx(cfg, keywords, cats, &out))
                } else {
                    let sel = tpl::render(&s(get(f, "selector")), &ctx(cfg, keywords, cats, &out));
                    jget(row, parent, &sel).map(json_text).unwrap_or_default()
                };
                val = apply_filters(val, get(f, "filters"), cfg, keywords, cats, &out);
                if val.is_empty()
                    && let Some(d) = get(f, "default")
                {
                    val = tpl::render(&s(Some(d)), &ctx(cfg, keywords, cats, &out));
                }
                val = apply_case(val, get(f, "case"));
                out.insert(name.clone(), val);
            }
            out
        })
        .collect()
}

// ─── XML (torznab/RSS feeds) ────────────────────────────────────────────────

#[derive(Debug, Default)]
struct XNode {
    tag: String,
    attrs: Vec<(String, String)>,
    text: String,
    kids: Vec<XNode>,
}

/// Local name without a namespace prefix, case-folded: `<torznab:attr>` is
/// `attr`, `<pubDate>` is `pubdate`.
fn local(tag: &str) -> String {
    tag.rsplit(':').next().unwrap_or(tag).to_ascii_lowercase()
}

impl XNode {
    fn text_collapsed(&self) -> String {
        self.text.split_whitespace().collect::<Vec<_>>().join(" ")
    }
    fn attr(&self, key: &str) -> Option<&str> {
        let want = local(key);
        self.attrs
            .iter()
            .find(|(k, _)| local(k) == want)
            .map(|(_, v)| v.as_str())
    }
}

/// Feed-shaped XML into a small tree. Text is trimmed and whitespace collapsed.
fn parse_xml(body: &str) -> XNode {
    use quick_xml::events::{BytesStart, Event};
    fn node_from(e: &BytesStart) -> XNode {
        let mut n = XNode {
            tag: e.name().as_ref().to_owned(),
            ..Default::default()
        };
        for a in e.attributes().flatten() {
            n.attrs.push((
                a.key.as_ref().to_owned(),
                a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .map(|c| c.into_owned())
                    .unwrap_or_default(),
            ));
        }
        n
    }
    let mut reader = quick_xml::Reader::from_str(body);
    // No trim_text: whitespace between text runs and entity refs is significant
    // (`Ubuntu &amp; Friends`); collapse it when reading the node instead.
    reader.config_mut().trim_text(false);
    let mut root = XNode {
        tag: "#root".into(),
        ..Default::default()
    };
    let mut stack: Vec<XNode> = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => stack.push(node_from(&e)),
            Ok(Event::Empty(e)) => {
                let n = node_from(&e);
                match stack.last_mut() {
                    Some(p) => p.kids.push(n),
                    None => root.kids.push(n),
                }
            }
            Ok(Event::Text(e)) => {
                if let Some(cur) = stack.last_mut() {
                    cur.text
                        .push_str(&e.xml_content(quick_xml::XmlVersion::Implicit1_0));
                }
            }
            Ok(Event::End(_)) => {
                if let Some(n) = stack.pop() {
                    match stack.last_mut() {
                        Some(p) => p.kids.push(n),
                        None => root.kids.push(n),
                    }
                }
            }
            // quick-xml 0.42 emits `&amp;`-style references as their own event.
            Ok(Event::GeneralRef(e)) => {
                if let Some(cur) = stack.last_mut() {
                    let ch = e.resolve_char_ref().ok().flatten().or_else(|| {
                        let name = e.xml_content(quick_xml::XmlVersion::Implicit1_0);
                        match name.trim() {
                            "amp" => Some('&'),
                            "lt" => Some('<'),
                            "gt" => Some('>'),
                            "quot" => Some('"'),
                            "apos" => Some('\''),
                            _ => None,
                        }
                    });
                    if let Some(c) = ch {
                        cur.text.push(c);
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    root
}

/// Rows are the elements whose local name is the last component of the row
/// selector (`rss > channel > item` and `channel > item` both mean `<item>`
/// anywhere in the feed) — `ponytail:` path steps are not enforced.
fn find_tag<'a>(node: &'a XNode, want: &str, out: &mut Vec<&'a XNode>) {
    for k in &node.kids {
        if local(&k.tag) == want {
            out.push(k);
        }
        find_tag(k, want, out);
    }
}

fn xselect<'a>(node: &'a XNode, sel: &str) -> Option<&'a XNode> {
    let sel = sel.trim();
    if let Some(inner) = sel.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        let (key, val) = inner.split_once('=')?;
        let val = val.trim().trim_matches('"').trim_matches('\'');
        return node
            .kids
            .iter()
            .find(|k| k.attr(key).is_some_and(|a| a.eq_ignore_ascii_case(val)));
    }
    let want = local(sel);
    if let Some(k) = node.kids.iter().find(|k| local(&k.tag) == want) {
        return Some(k);
    }
    node.kids.iter().find_map(|k| xselect(k, sel))
}

fn extract_xml(
    search: &Yaml,
    body: &str,
    rows_sel: &str,
    cfg: &BTreeMap<String, String>,
    keywords: &str,
    cats: &[String],
) -> Vec<Fields> {
    let root = parse_xml(body);
    let tag = local(
        rows_sel
            .rsplit('>')
            .map(str::trim)
            .find(|t| !t.is_empty())
            .unwrap_or("item"),
    );
    let mut rows = Vec::new();
    find_tag(&root, &tag, &mut rows);
    let Some(spec) = get(search, "fields").and_then(Yaml::as_object) else {
        return vec![];
    };
    rows.iter()
        .map(|row| {
            let mut out = Fields::new();
            for (name, f) in spec {
                let mut val = if get(f, "text").is_some() {
                    tpl::render(&s(get(f, "text")), &ctx(cfg, keywords, cats, &out))
                } else {
                    let sel = tpl::render(&s(get(f, "selector")), &ctx(cfg, keywords, cats, &out));
                    xselect(row, &sel)
                        .map(|n| match get(f, "attribute").and_then(Yaml::as_str) {
                            Some(a) => n.attr(a).unwrap_or("").trim().to_string(),
                            None => n.text_collapsed(),
                        })
                        .unwrap_or_default()
                };
                val = apply_filters(val, get(f, "filters"), cfg, keywords, cats, &out);
                if val.is_empty()
                    && let Some(d) = get(f, "default")
                {
                    val = tpl::render(&s(Some(d)), &ctx(cfg, keywords, cats, &out));
                }
                val = apply_case(val, get(f, "case"));
                out.insert(name.clone(), val);
            }
            out
        })
        .collect()
}

/// Field-level `case:` map (showrss): `:contains("720p")` keys and a `*`
/// default, evaluated in definition order against the extracted value.
fn apply_case(val: String, case: Option<&Yaml>) -> String {
    let Some(map) = case.and_then(Yaml::as_object) else {
        return val;
    };
    for (pat, out) in map {
        let hit = if pat == "*" {
            true
        } else if let Some(rest) = pat.strip_prefix(":contains(") {
            let x = rest
                .trim_end_matches(')')
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            val.contains(x)
        } else {
            // Bare key = substring (yts: `"720p": 45`).
            !pat.is_empty() && val.to_lowercase().contains(&pat.to_lowercase())
        };
        if hit {
            return yz(out);
        }
    }
    val
}

// ─── filters ─────────────────────────────────────────────────────────────────

fn filter_args(
    f: &Yaml,
    cfg: &BTreeMap<String, String>,
    keywords: &str,
    cats: &[String],
    result: &Fields,
) -> Vec<String> {
    let render = |v: &Yaml| tpl::render(&s(Some(v)), &ctx(cfg, keywords, cats, result));
    match get(f, "args") {
        Some(Yaml::Array(a)) => a.iter().map(render).collect(),
        Some(v) if !v.is_null() => vec![render(v)],
        _ => Vec::new(),
    }
}

fn apply_filters(
    mut val: String,
    filters: Option<&Yaml>,
    cfg: &BTreeMap<String, String>,
    keywords: &str,
    cats: &[String],
    result: &Fields,
) -> String {
    for f in filters.and_then(Yaml::as_array).into_iter().flatten() {
        let name = s(get(f, "name"));
        let a = filter_args(f, cfg, keywords, cats, result);
        let arg = |i: usize| a.get(i).cloned().unwrap_or_default();
        val = match name.as_str() {
            "re_replace" => match regex::Regex::new(&arg(0)) {
                Ok(re) => re.replace_all(&val, arg(1).as_str()).into_owned(),
                Err(_) => val,
            },
            "replace" => val.replace(&arg(0), &arg(1)),
            "regexp" => regex::Regex::new(&arg(0))
                .ok()
                .and_then(|re| re.captures(&val))
                .map(|c| {
                    c.get(1)
                        .or_else(|| c.get(0))
                        .map(|m| m.as_str().to_string())
                        .unwrap_or_default()
                })
                .unwrap_or_default(),
            "append" => val + &arg(0),
            "prepend" => arg(0) + &val,
            "split" => {
                let idx: usize = arg(1).parse().unwrap_or(0);
                val.split(&arg(0)).nth(idx).unwrap_or("").to_string()
            }
            "trim" => val.trim().to_string(),
            "tolower" => val.to_lowercase(),
            "urldecode" => urldecode(&val),
            "validfilename" => val
                .chars()
                .map(|c| {
                    if "\\/:*?\"<>|".contains(c) || (c as u32) < 0x20 {
                        '_'
                    } else {
                        c
                    }
                })
                .collect(),
            "andmatch" => {
                // Keep the value only when it contains every keyword token.
                let low = val.to_lowercase();
                if keywords
                    .split_whitespace()
                    .all(|k| low.contains(&k.to_lowercase()))
                {
                    val
                } else {
                    String::new()
                }
            }
            "querystring" => querystring(&val, &arg(0)),
            "dateparse" => dateparse(&val, &arg(0)).unwrap_or_default(),
            "fuzzytime" => fuzzytime(&val).unwrap_or_default(),
            "timeago" => timeago(&val).unwrap_or_default(),
            // info_* are Jackett markers, not transforms; the audit blocks the
            // definitions that actually need them (FlareSolverr, category 8000).
            _ => val,
        };
    }
    val
}

fn urldecode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn querystring(url: &str, key: &str) -> String {
    let q = url.split_once('?').map(|(_, q)| q).unwrap_or("");
    q.split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.to_string())
        .unwrap_or_default()
}

// ─── dates ───────────────────────────────────────────────────────────────────

/// Convert a Go reference layout (and the .NET-style layouts a few definitions
/// carry, e.g. `htt MMM. d`) to a chrono format string.
fn chrono_layout(layout: &str) -> String {
    const TOKENS: &[(&str, &str)] = &[
        ("2006", "%Y"),
        ("dddd", "%A"),
        ("ddd", "%a"),
        ("zzz", "%:z"),
        ("Z07:00", "%:z"),
        ("-0700", "%z"),
        ("January", "%B"),
        ("Monday", "%A"),
        ("2006", "%Y"),
        ("MMMM", "%B"),
        ("MMM", "%b"),
        ("Mon", "%a"),
        ("Jan", "%b"),
        ("MST", "%Z"),
        ("GMT", "%Z"),
        ("UTC", "%Z"),
        ("yyyy", "%Y"),
        ("HH", "%H"),
        ("MM", "%m"),
        ("mm", "%M"),
        ("ss", "%S"),
        ("yy", "%y"),
        ("dd", "%d"),
        ("15", "%H"),
        ("03", "%I"),
        ("01", "%m"),
        ("02", "%d"),
        ("04", "%M"),
        ("05", "%S"),
        ("06", "%y"),
        ("PM", "%p"),
        ("pm", "%P"),
        ("htt", "%I%P"),
        ("hh", "%I"),
        ("06", "%y"),
        ("1", "%m"),
        ("2", "%d"),
        ("3", "%I"),
        ("4", "%M"),
        ("5", "%S"),
        ("h", "%I"),
        ("d", "%d"),
    ];
    let chars: Vec<char> = layout.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let rest: String = chars[i..].iter().collect();
        if let Some((tok, fmt)) = TOKENS.iter().find(|(t, _)| rest.starts_with(t)) {
            out.push_str(fmt);
            i += tok.chars().count();
        } else {
            if chars[i] == '%' {
                out.push('%');
            }
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn parse_with(s: &str, layout: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    use chrono::Datelike;
    let fmt = chrono_layout(layout);
    let t = s.trim();
    let now = chrono::Utc::now();
    let has_year = fmt.contains("%Y") || fmt.contains("%y");
    let has_day = fmt.contains("%d");
    let has_time = ["%H", "%I", "%M", "%S"].iter().any(|x| fmt.contains(x));
    if !has_year
        && !has_day
        && has_time
        && let Ok(nt) = chrono::NaiveTime::parse_from_str(t, &fmt)
    {
        return Some(now.date_naive().and_time(nt).and_utc());
    }
    if has_time {
        if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(t, &fmt) {
            return Some(dt.and_utc());
        }
        if !has_year
            && let Ok(dt) = chrono::NaiveDateTime::parse_from_str(
                &format!("{} {t}", now.year()),
                &format!("2006 {fmt}"),
            )
        {
            return Some(dt.and_utc());
        }
    } else {
        if let Ok(d) = chrono::NaiveDate::parse_from_str(t, &fmt) {
            return Some(d.and_hms_opt(0, 0, 0)?.and_utc());
        }
        if !has_year
            && let Ok(d) = chrono::NaiveDate::parse_from_str(
                &format!("{} {t}", now.year()),
                &format!("2006 {fmt}"),
            )
        {
            return Some(d.and_hms_opt(0, 0, 0)?.and_utc());
        }
    }
    None
}

/// `YYYY-MM-DDTHH:MM:SS` in UTC — what Jackett's dateparse yields.
fn rfc2822(dt: chrono::DateTime<chrono::Utc>) -> String {
    dt.to_rfc2822()
}

fn dateparse(val: &str, layout: &str) -> Option<String> {
    // A bare unix timestamp is accepted by the filter too.
    if let Ok(ts) = val.trim().parse::<i64>() {
        return chrono::DateTime::from_timestamp(ts, 0).map(rfc2822);
    }
    parse_with(val, layout).map(rfc2822)
}

/// `fuzzytime`: "12:25am" / "7am" / "Today 12:25am" → today's date at that time.
fn fuzzytime(val: &str) -> Option<String> {
    let t = val.trim();
    let time = t.rsplit_once(' ').map(|(_, x)| x).unwrap_or(t);
    parse_with(time, "3:04pm")
        .or_else(|| parse_with(time, "3pm"))
        .map(rfc2822)
}

/// `timeago`: "3 days ago", "1 month ago".
fn timeago(val: &str) -> Option<String> {
    let re =
        regex::Regex::new(r"(?i)(\d+)\s+(second|minute|hour|day|week|month|year)s?\s+ago").ok()?;
    let c = re.captures(val)?;
    let n: i64 = c.get(1)?.as_str().parse().ok()?;
    let unit = match c.get(2)?.as_str().to_lowercase().as_str() {
        "second" => chrono::Duration::seconds(n),
        "minute" => chrono::Duration::minutes(n),
        "hour" => chrono::Duration::hours(n),
        "day" => chrono::Duration::days(n),
        "week" => chrono::Duration::weeks(n),
        "month" => chrono::Duration::days(n * 30),
        _ => chrono::Duration::days(n * 365),
    };
    Some(rfc2822(chrono::Utc::now() - unit))
}

// ─── result mapping ──────────────────────────────────────────────────────────

fn parse_size(val: &str) -> Option<u64> {
    let re = regex::Regex::new(r"(?i)(\d+(?:[.,]\d+)?)\s*([kmgtp]?i?b)").ok()?;
    let c = re.captures(val)?;
    let num: f64 = c.get(1)?.as_str().replace(',', ".").parse().ok()?;
    let mult = match c.get(2)?.as_str().to_lowercase().as_str() {
        "b" => 1.0,
        "kb" => 1e3,
        "kib" => 1024.0,
        "mb" => 1e6,
        "mib" => 1024f64.powi(2),
        "gb" => 1e9,
        "gib" => 1024f64.powi(3),
        "tb" => 1e12,
        "tib" => 1024f64.powi(4),
        "pb" => 1e15,
        "pib" => 1024f64.powi(5),
        _ => return None,
    };
    Some((num * mult) as u64)
}

/// Map the definition's category value (an `id` or a `desc`) to Jackett's
/// `cat` label, e.g. `36` → `Books`.
pub fn map_category(def: &Yaml, value: &str) -> Option<String> {
    let v = value.trim();
    if v.is_empty() {
        return None;
    }
    let maps = def.get("caps")?.get("categorymappings")?.as_array()?;
    for m in maps {
        let id = s(get(m, "id"));
        let desc = s(get(m, "desc"));
        if id == v || desc.eq_ignore_ascii_case(v) {
            let cat = s(get(m, "cat"));
            if !cat.is_empty() {
                return Some(cat);
            }
        }
    }
    None
}

/// A definition with no `dateparse` on `date` hands over a unix timestamp
/// verbatim (thepiratebay's `added`); make it the same RFC 2822 text the
/// dateparse filter emits, so the UI sorts and renders one shape.
fn unix_date(d: &str) -> Option<String> {
    let t = d.trim();
    if t.is_empty() {
        return None;
    }
    match t.parse::<i64>() {
        Ok(ts) => chrono::DateTime::from_timestamp(ts, 0).map(rfc2822),
        Err(_) => Some(t.to_string()),
    }
}

fn abs(base: &str, href: &str) -> String {
    if href.starts_with("http") || href.is_empty() {
        href.to_string()
    } else {
        format!(
            "{}/{}",
            base.trim_end_matches('/'),
            href.trim_start_matches('/')
        )
    }
}

/// Convert the extracted fields into a TorrentX row. `base` is the definition's
/// first link; `tracker` is the source's display name.
pub fn to_result(def: &Yaml, f: &Fields, tracker: &str, base: &str) -> Option<TorrentResult> {
    let title = f
        .get("title")
        .cloned()
        .unwrap_or_default()
        .trim()
        .to_string();
    if title.is_empty() {
        return None;
    }
    let details = f.get("details").map(|d| abs(base, d));
    // XML feeds name the magnet field `magnet:` (enclosure url), HTML/JSON ones
    // `download:`.
    let dl = f
        .get("download")
        .or_else(|| f.get("magnet"))
        .cloned()
        .unwrap_or_default();
    let hash = f.get("infohash").cloned().unwrap_or_default();
    let magnet = if dl.starts_with("magnet:") {
        Some(dl.clone())
    } else if !hash.is_empty() {
        Some(crate::sources::magnet(&hash, &title))
    } else {
        None
    };
    let link = if dl.is_empty() || dl.starts_with("magnet:") {
        details.clone()
    } else {
        Some(abs(base, &dl))
    };
    let category_desc = f
        .get("category")
        .and_then(|c| map_category(def, c))
        .or_else(|| f.get("category").cloned().filter(|c| !c.is_empty()));
    Some(TorrentResult {
        title,
        tracker: Some(tracker.to_string()),
        category_desc,
        size: f
            .get("size")
            .and_then(|s| parse_size(s))
            .or_else(|| f.get("size").and_then(|s| s.parse().ok())),
        seeders: f.get("seeders").and_then(|v| v.parse().ok()),
        peers: f.get("leechers").and_then(|v| v.parse().ok()),
        publish_date: f.get("date").and_then(|d| unix_date(d)),
        magnet_uri: magnet,
        link,
        details,
        also_on: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!(
            "{}/tests/fixtures/cardigann/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    }

    fn load(name: &str) -> Yaml {
        serde_saphyr::from_str(&fixture(name)).unwrap()
    }

    #[test]
    fn fixture_1337x_yields_20_full_rows() {
        let def = load("1337x.yml");
        let cfg = crate::cardigann::config_defaults(&def);
        let body = fixture("1337x-search-ubuntu.html");
        let rows = extract(&def, &body, &cfg, "ubuntu", &[]);
        assert_eq!(rows.len(), 20, "rows selector matched {}", rows.len());
        let r = &rows[0];
        assert_eq!(
            r["title"],
            "Ubuntu MATE 16.04.2 [MATE][armhf][img.xz][Uzerus]"
        );
        assert_eq!(
            r["details"],
            "/torrent/2099267/Ubuntu-MATE-16-04-2-MATE-armhf-img-xz-Uzerus/"
        );
        assert_eq!(r["seeders"], "260");
        assert_eq!(r["leechers"], "2");
        assert_eq!(r["_username"], "Uzerus");
        assert_eq!(r["date"], "Tue, 7 Mar 2017 00:00:00 +0000");
        // A 2024 upload is on the recent page with "7am Sep. 14th" style dates:
        let res = to_result(&def, r, "1337x", "https://1337x.to/").unwrap();
        assert_eq!(res.size, Some(1_100_000_000));
        assert_eq!(res.seeders, Some(260));
        assert_eq!(res.category_desc.as_deref(), Some("PC")); // 1337x id 36 -> Apps/Other
        assert_eq!(
            res.details.as_deref(),
            Some("https://1337x.to/torrent/2099267/Ubuntu-MATE-16-04-2-MATE-armhf-img-xz-Uzerus/")
        );
    }

    #[test]
    fn thepiratebay_fixture_yields_100_rows_from_json() {
        let def = load("thepiratebay.yml");
        let cfg = crate::cardigann::config_defaults(&def);
        assert_eq!(
            render_path(&def, 0, &cfg, "ubuntu", &[]).unwrap(),
            "https://apibay.org/q.php?q=ubuntu&cat="
        );
        let body = fixture("thepiratebay-apibay-ubuntu.json");
        let rows = extract(&def, &body, &cfg, "ubuntu", &[]);
        assert_eq!(rows.len(), 100);
        let r = &rows[0];
        assert_eq!(r["title"], "Ubuntu 22.04 LTS");
        assert_eq!(r["infohash"], "2C6B6858D61DA9543D4231A71DB4B1C9264B0685");
        assert_eq!(r["size"], "3654957056");
        let res = to_result(&def, r, "The Pirate Bay", "https://thepiratebay.org/").unwrap();
        assert_eq!(res.size, Some(3_654_957_056));
        assert!(
            res.magnet_uri
                .as_deref()
                .unwrap()
                .starts_with("magnet:?xt=urn:btih:2C6B68")
        );
        assert!(res.publish_date.as_deref().unwrap().contains("2022"));
    }

    #[test]
    fn xml_torznab_feed_rows_and_fields() {
        let def: Yaml = serde_saphyr::from_str(
            r#"
id: t
type: public
search:
  paths:
    - path: api/torznab
      response:
        type: xml
  inputs:
    t: "{{ .Query.Type }}"
    q: "{{ .Keywords }}"
  rows:
    selector: rss > channel > item
  fields:
    title:
      selector: title
    details:
      selector: guid
    magnet:
      selector: enclosure
      attribute: url
    category:
      selector: "[name=category]"
      attribute: value
    size:
      selector: "[name=size]"
      attribute: value
    date:
      selector: pubDate
      filters:
        - name: dateparse
          args: "ddd, dd MMM yyyy HH:mm:ss zzz"
"#,
        )
        .unwrap();
        let body = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
<channel>
<item>
  <title>Ubuntu &amp; Friends</title>
  <guid>https://example.test/1</guid>
  <pubDate>Wed, 15 Apr 2026 02:01:34 +0000</pubDate>
  <enclosure url="magnet:?xt=urn:btih:abc" type="application/x-bittorrent"/>
  <torznab:attr name="category" value="3000"/>
  <torznab:attr name="size" value="2048"/>
</item>
</channel>
</rss>"#;
        assert_eq!(response_type(&def), "xml");
        let rows = extract(&def, body, &BTreeMap::new(), "ubuntu", &[]);
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!(r["title"], "Ubuntu & Friends");
        assert_eq!(r["details"], "https://example.test/1");
        assert_eq!(r["magnet"], "magnet:?xt=urn:btih:abc");
        assert_eq!(r["category"], "3000");
        assert_eq!(r["size"], "2048");
        let res = to_result(&def, r, "T", "https://example.test/").unwrap();
        assert!(
            res.magnet_uri
                .unwrap()
                .starts_with("magnet:?xt=urn:btih:abc")
        );
        assert!(res.publish_date.unwrap().contains("2026"));
    }

    #[test]
    fn rows_level_andmatch_drops_non_matching_titles() {
        let def: Yaml = serde_saphyr::from_str(
            r#"
id: t
type: public
search:
  paths:
    - path: feed
      response:
        type: xml
  rows:
    selector: rss > channel > item
    filters:
      - name: andmatch
  fields:
    title:
      selector: title
    details:
      selector: link
"#,
        )
        .unwrap();
        let body = r#"<rss><channel>
<item><title>Ubuntu 24.04 released</title><link>https://x/1</link></item>
<item><title>Drag Race S07E05</title><link>https://x/2</link></item>
</channel></rss>"#;
        let rows = extract(&def, body, &BTreeMap::new(), "ubuntu", &[]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["title"], "Ubuntu 24.04 released");
    }

    #[test]
    fn case_map_contains_and_default() {
        let case: Yaml =
            serde_saphyr::from_str("\":contains(\\\"720p\\\")\": 2\n\"*\": 1").unwrap();
        assert_eq!(apply_case("Show 720p WEB".into(), Some(&case)), "2");
        assert_eq!(apply_case("Show 480p".into(), Some(&case)), "1");
        // Bare keys are substrings (yts).
        let bare: Yaml = serde_saphyr::from_str("\"720p\": 45\n\"1080p\": 44\n\"*\": 45").unwrap();
        assert_eq!(apply_case("1080p".into(), Some(&bare)), "44");
        assert_eq!(apply_case("720p".into(), Some(&bare)), "45");
        assert_eq!(apply_case("unknown".into(), Some(&bare)), "45");
    }

    #[test]
    fn fixture_yts_flattens_movie_torrents_with_parent_fields() {
        let def = load("yts.yml");
        let cfg = crate::cardigann::config_defaults(&def);
        assert_eq!(
            cfg.get("sitelink").map(String::as_str),
            Some("https://yts.pw/")
        );
        assert_eq!(
            cfg.get("apiurl").map(String::as_str),
            Some("movies-api.accel.li")
        );
        let body = fixture("yts-matrix.json");
        let rows = extract(&def, &body, &cfg, "matrix", &[]);
        assert_eq!(rows.len(), 9, "3 movies x torrents");
        assert_eq!(
            rows[0]["title"],
            "Matrix Generation (2024) 720p WEBRip x264 -YTS"
        );
        assert_eq!(rows[0]["category"], "45");
        assert_eq!(
            rows[0]["infohash"],
            "937C8886C8FD31240898B0DE40DE9E104A926F7E"
        );
        assert_eq!(rows[1]["category"], "44");
        assert_eq!(
            rows[1]["infohash"],
            "47C3A66A7D04065607F97AAB5CBFA651C136D90A"
        );
        let res = to_result(&def, &rows[0], "YTS", "https://yts.mx/").unwrap();
        assert_eq!(res.size, Some(511_568_773));
        assert_eq!(res.seeders, Some(4));
        assert_eq!(res.category_desc.as_deref(), Some("Movies/HD"));
        assert!(
            res.details.unwrap().starts_with("https://yts.pw/"),
            "sitelink rewrite must keep the slash"
        );
    }

    #[test]
    fn field_remove_drops_descendants_from_html_text() {
        let def: Yaml = serde_saphyr::from_str(
            r#"
id: t
type: public
search:
  paths:
    - path: x
  rows:
    selector: tr
  fields:
    title:
      selector: td
      remove: p
"#,
        )
        .unwrap();
        let body = "<table><tr><td>Real Title <p>junk</p></td></tr></table>";
        let rows = extract(&def, body, &BTreeMap::new(), "", &[]);
        assert_eq!(rows[0]["title"], "Real Title");
    }

    #[test]
    fn size_and_date_helpers() {
        assert_eq!(parse_size("1.1 GB"), Some(1_100_000_000));
        assert_eq!(parse_size("77.0 MB"), Some(77_000_000));
        assert_eq!(parse_size("512 KiB"), Some(524_288));
        assert_eq!(parse_size("3654957056"), None);
        assert!(
            dateparse("Sep. 14 2024", "MMM. d yy").is_some()
                || dateparse("Sep. 14 24", "MMM. d yy").is_some()
        );
        let d = dateparse("Apr. 18 11", "MMM. d yy").unwrap();
        assert!(d.contains("2011"), "{d}");
        assert!(fuzzytime("12:25am").unwrap().contains("00:25"));
        assert!(timeago("3 days ago").is_some());
    }
}
