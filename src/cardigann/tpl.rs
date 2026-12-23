//! The Go-template subset Cardigann definitions use.
//!
//! 83 of the 84 public definitions put `{{ }}` in their search path, rows
//! selector or `text:` fields, so nothing runs without this. The audit's
//! supported set is the contract: `if`/`else`/`end`, `and`/`or`/`not`,
//! `eq`/`ne`, `join`, `.Keywords`, `.Categories`, `.Config.*`, `.Result.*`,
//! `.True`/`.False`, string/number literals and parentheses.
//!
//! Deliberate simplifications (`ponytail:`):
//! - values are strings/bools/lists, not Go's reflection types; `eq` compares
//!   stringified operands, so `(eq .Config.x .False)` works with the option
//!   defaults Jackett stores as text.
//! - truthiness treats the string "false" as false (Go would call it truthy);
//!   definitions use `.Config.x` as booleans via `if .Config.x`, never `if eq`.
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Str(String),
    Bool(bool),
    List(Vec<String>),
}

impl Val {
    fn truthy(&self) -> bool {
        match self {
            Val::Bool(b) => *b,
            Val::Str(s) => !s.is_empty() && !s.eq_ignore_ascii_case("false"),
            Val::List(l) => !l.is_empty(),
        }
    }
    fn as_text(&self) -> String {
        match self {
            Val::Str(s) => s.clone(),
            Val::Bool(b) => b.to_string(),
            Val::List(l) => l.join(","),
        }
    }
}

/// Values a definition template can read. Missing keys are empty strings.
pub struct Ctx<'a> {
    pub config: &'a BTreeMap<String, String>,
    pub keywords: &'a str,
    pub categories: &'a [String],
    pub result: &'a BTreeMap<String, String>,
    /// `.` inside `{{ range }}` — the current item; `None` outside a loop.
    pub dot: Option<&'a str>,
}

impl Ctx<'_> {
    fn lookup(&self, field: &str) -> Val {
        if let Some(k) = field.strip_prefix("Config.") {
            return Val::Str(self.config.get(k).cloned().unwrap_or_default());
        }
        if let Some(k) = field.strip_prefix("Result.") {
            return Val::Str(self.result.get(k).cloned().unwrap_or_default());
        }
        match field {
            "" => Val::Str(self.dot.unwrap_or_default().to_string()),
            "Keywords" | "Query" => Val::Str(self.keywords.to_string()),
            "Categories" => Val::List(self.categories.to_vec()),
            // Search query fields: `search.inputs` templates read `.Query.Type`
            // (always `search` here) and the mode-specific slots, all empty.
            q if q.starts_with("Query.") => Val::Str(if q == "Query.Type" {
                "search".to_string()
            } else {
                String::new()
            }),
            // 0magnet's input defaults an empty query to `{{ .Today.Year }}`.
            "Today.Year" => Val::Str(chrono::Utc::now().format("%Y").to_string()),
            "Today.Month" => Val::Str(chrono::Utc::now().format("%m").to_string()),
            "Today.Day" => Val::Str(chrono::Utc::now().format("%d").to_string()),
            "True" => Val::Bool(true),
            "False" => Val::Bool(false),
            _ => Val::Str(String::new()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    LParen,
    RParen,
    Field(String),
    Str(String),
    Num(String),
    Word(String),
}

fn tokenize(expr: &str) -> Vec<Tok> {
    let b: Vec<char> = expr.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '(' {
            out.push(Tok::LParen);
            i += 1;
        } else if c == ')' {
            out.push(Tok::RParen);
            i += 1;
        } else if c == '"' || c == '`' {
            let mut s = String::new();
            i += 1;
            while i < b.len() && b[i] != c {
                if c == '"' && b[i] == '\\' && i + 1 < b.len() {
                    i += 1;
                    match b[i] {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'r' => s.push('\r'),
                        'u' => {
                            let hex: String = b
                                .get(i + 1..i + 5)
                                .map(|h| h.iter().collect())
                                .unwrap_or_default();
                            if let Some(ch) =
                                u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                            {
                                s.push(ch);
                                i += 4;
                            }
                        }
                        '\\' => s.push('\\'),
                        other => {
                            // Regex escapes (`\s`, `\d`) must survive verbatim.
                            s.push('\\');
                            s.push(other);
                        }
                    }
                } else {
                    s.push(b[i]);
                }
                i += 1;
            }
            i += 1;
            out.push(Tok::Str(s));
        } else if c == '.' {
            let start = i + 1;
            i = start;
            while i < b.len()
                && (b[i].is_alphanumeric() || b[i] == '_' || b[i] == '.' || b[i] == '-')
            {
                i += 1;
            }
            out.push(Tok::Field(b[start..i].iter().collect()));
        } else if c.is_ascii_digit() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == '.') {
                i += 1;
            }
            out.push(Tok::Num(b[start..i].iter().collect()));
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            out.push(Tok::Word(b[start..i].iter().collect()));
        } else {
            i += 1;
        }
    }
    out
}

struct Parser<'a, 'c> {
    toks: Vec<Tok>,
    pos: usize,
    ctx: &'a Ctx<'c>,
}

impl Parser<'_, '_> {
    fn starts_term(&self) -> bool {
        matches!(
            self.toks.get(self.pos),
            Some(Tok::LParen | Tok::Field(_) | Tok::Str(_) | Tok::Num(_) | Tok::Word(_))
        )
    }

    fn term(&mut self) -> Val {
        let tok = self.toks.get(self.pos).cloned();
        self.pos += 1;
        match tok {
            Some(Tok::LParen) => {
                let v = self.expr();
                if matches!(self.toks.get(self.pos), Some(Tok::RParen)) {
                    self.pos += 1;
                }
                v
            }
            Some(Tok::Field(f)) => self.ctx.lookup(&f),
            Some(Tok::Str(s)) | Some(Tok::Num(s)) => Val::Str(s),
            Some(Tok::Word(w)) => match w.as_str() {
                "and" => {
                    let mut last = Val::Bool(true);
                    while self.starts_term() {
                        last = self.term();
                        if !last.truthy() {
                            break;
                        }
                    }
                    last
                }
                // Go's `or` returns the first truthy operand, not a bool — 1337x
                // (and others) render `{{ or .Result.a .Result.b }}` as a value.
                "or" => {
                    let mut last = Val::Bool(false);
                    while self.starts_term() {
                        last = self.term();
                        if last.truthy() {
                            break;
                        }
                    }
                    last
                }
                "not" => Val::Bool(!self.term().truthy()),
                "eq" | "ne" => {
                    let a = self.term().as_text();
                    let b = self.term().as_text();
                    let eq = a.eq_ignore_ascii_case(&b);
                    Val::Bool(if w == "eq" { eq } else { !eq })
                }
                "re_replace" => {
                    let val = self.term().as_text();
                    let pat = self.term().as_text();
                    let rep = self.term().as_text();
                    match regex::Regex::new(&pat) {
                        Ok(re) => Val::Str(re.replace_all(&val, rep.as_str()).into_owned()),
                        Err(_) => Val::Str(val),
                    }
                }
                "join" => {
                    let list = self.term();
                    let sep = self.term().as_text();
                    match list {
                        Val::List(l) => Val::Str(l.join(&sep)),
                        other => Val::Str(other.as_text()),
                    }
                }
                _ => Val::Str(String::new()),
            },
            _ => Val::Str(String::new()),
        }
    }

    fn expr(&mut self) -> Val {
        self.term()
    }
}

/// Evaluate one `{{ ... }}` body against `ctx`.
fn eval(expr: &str, ctx: &Ctx) -> Val {
    let mut p = Parser {
        toks: tokenize(expr),
        pos: 0,
        ctx,
    };
    p.expr()
}

#[derive(Debug)]
enum Node {
    Text(String),
    Out(String),
    If {
        cond: String,
        then: Vec<Node>,
        els: Vec<Node>,
    },
    Range {
        list: String,
        body: Vec<Node>,
    },
}

fn parse(tpl: &str) -> Vec<Node> {
    // Returns the nodes up to the matching `else`/`end`; the caller reads which
    // marker stopped us from the shared cursor.
    fn seq(tpl: &str, cur: &mut usize) -> (Vec<Node>, String) {
        let mut nodes = Vec::new();
        while let Some(rel) = tpl[*cur..].find("{{") {
            let start = *cur + rel;
            if start > *cur {
                nodes.push(Node::Text(tpl[*cur..start].to_string()));
            }
            let Some(end_rel) = tpl[start..].find("}}") else {
                break;
            };
            let end = start + end_rel;
            let body = tpl[start + 2..end]
                .trim()
                .trim_end_matches('-')
                .trim_start_matches('-')
                .trim()
                .to_string();
            *cur = end + 2;
            let (kind, rest) = if let Some(c) = body.strip_prefix("if ") {
                ("if", c.to_string())
            } else if let Some(c) = body.strip_prefix("range ") {
                ("range", c.to_string())
            } else {
                (body.as_str(), String::new())
            };
            match kind {
                "if" => {
                    let (then, marker) = seq(tpl, cur);
                    let els = if marker == "else" {
                        seq(tpl, cur).0
                    } else {
                        Vec::new()
                    };
                    nodes.push(Node::If {
                        cond: rest,
                        then,
                        els,
                    });
                }
                // `{{ range .Categories }}...{{ end }}` — no `range ... else`
                // form in the definitions; the marker is always `end`.
                "range" => {
                    let (loop_body, _) = seq(tpl, cur);
                    nodes.push(Node::Range {
                        list: rest,
                        body: loop_body,
                    });
                }
                "else" | "end" => return (nodes, kind.to_string()),
                _ => nodes.push(Node::Out(body)),
            }
        }
        // Text after the last action belongs to this block; when a stop
        // marker ended the loop, `cur` is already past its `}}` and the
        // remaining text belongs to the caller's parent block.
        if *cur < tpl.len() && tpl[*cur..].find("{{").is_none() {
            nodes.push(Node::Text(tpl[*cur..].to_string()));
            *cur = tpl.len();
        }
        (nodes, String::new())
    }
    let mut cur = 0;
    let (nodes, _) = seq(tpl, &mut cur);
    nodes
}

fn render_nodes(nodes: &[Node], ctx: &Ctx, out: &mut String) {
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(t),
            Node::Out(e) => out.push_str(&eval(e, ctx).as_text()),
            Node::If { cond, then, els } => {
                if eval(cond, ctx).truthy() {
                    render_nodes(then, ctx, out);
                } else {
                    render_nodes(els, ctx, out);
                }
            }
            Node::Range { list, body } => {
                if let Val::List(items) = eval(list, ctx) {
                    for item in &items {
                        let cx = Ctx {
                            dot: Some(item.as_str()),
                            ..*ctx
                        };
                        render_nodes(body, &cx, out);
                    }
                }
            }
        }
    }
}

/// Render a definition template. A malformed template renders the text around
/// its actions rather than panicking: one broken indexer must not take the
/// fan-out down.
pub fn render(tpl: &str, ctx: &Ctx) -> String {
    if !tpl.contains("{{") {
        return tpl.to_string();
    }
    let mut out = String::new();
    render_nodes(&parse(tpl), ctx, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn ctx<'a>(c: &'a BTreeMap<String, String>, r: &'a BTreeMap<String, String>) -> Ctx<'a> {
        Ctx {
            config: c,
            keywords: "ubuntu",
            categories: &[],
            result: r,
            dot: None,
        }
    }

    #[test]
    fn path_1337x_with_defaults_and_disablesort() {
        let c = cfg(&[
            ("sort", "time"),
            ("type", "desc"),
            ("disablesort", "false"),
            ("uploader", ""),
        ]);
        let r = BTreeMap::new();
        let def = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/cardigann/1337x.yml"
        ))
        .unwrap();
        let v: serde_json::Value = serde_saphyr::from_str(&def).unwrap();
        let paths = v["search"]["paths"].as_array().unwrap();
        let p0 = paths[0]["path"].as_str().unwrap();
        assert_eq!(render(p0, &ctx(&c, &r)), "sort-search/ubuntu/time/desc/1/");

        let mut no_sort = c.clone();
        no_sort.insert("disablesort".into(), "true".into());
        assert_eq!(render(p0, &ctx(&no_sort, &r)), "search/ubuntu/1/");

        let mut with_uploader = c.clone();
        with_uploader.insert("uploader".into(), "GalaxyRG".into());
        let rows = v["search"]["rows"]["selector"].as_str().unwrap();
        let sel = render(rows, &ctx(&with_uploader, &r));
        assert!(sel.contains(":contains(GalaxyRG)"), "{sel}");
        assert_eq!(render(rows, &ctx(&c, &r)), "tr:has(a[href^=\"/torrent/\"])");
    }

    #[test]
    fn dashed_config_keys_and_query_fields_resolve() {
        let c = cfg(&[("api-url", "feed.animetosho.net"), ("disablesort", "false")]);
        let r = BTreeMap::new();
        let cx = Ctx {
            config: &c,
            keywords: "dune",
            categories: &[],
            result: &r,
            dot: None,
        };
        assert_eq!(
            render("https://{{ .Config.api-url }}/api/torznab", &cx),
            "https://feed.animetosho.net/api/torznab"
        );
        assert_eq!(render("{{ .Query.Type }}", &cx), "search");
        assert_eq!(render("{{ .Query.Season }}", &cx), "");
        assert_eq!(
            render("{{ if .Keywords }}{{ .Keywords }}{{ else }}x{{ end }}", &cx),
            "dune"
        );
    }

    #[test]
    fn range_renders_each_category_and_empty_else() {
        let c = BTreeMap::new();
        let r = BTreeMap::new();
        let cats = vec!["1".to_string(), "42".to_string()];
        let cx = Ctx {
            config: &c,
            keywords: "",
            categories: &cats,
            result: &r,
            dot: None,
        };
        assert_eq!(
            render(
                "{{ if .Categories }}{{ range .Categories }}f[]={{.}}&{{end}}{{ else }}f[]=-1{{ end }}",
                &cx
            ),
            "f[]=1&f[]=42&"
        );
        assert_eq!(
            render("{{ range .Categories }}[{{.}}]{{end}}", &cx),
            "[1][42]"
        );
        let empty: Vec<String> = Vec::new();
        let cx0 = Ctx {
            categories: &empty,
            ..cx
        };
        assert_eq!(
            render(
                "{{ if .Categories }}{{ range .Categories }}f[]={{.}}&{{end}}{{ else }}f[]=-1{{ end }}",
                &cx0
            ),
            "f[]=-1"
        );
    }

    #[test]
    fn re_replace_template_function() {
        let c = BTreeMap::new();
        let r = BTreeMap::new();
        let cx = Ctx {
            config: &c,
            keywords: "spider  man",
            categories: &[],
            result: &r,
            dot: None,
        };
        assert_eq!(
            render("{{ re_replace .Keywords \"\\s+\" \"-\" }}", &cx),
            "spider-man"
        );
        assert_eq!(
            render("{{ re_replace .Config.empty \"a\" \"b\" }}", &cx),
            ""
        );
        let cx2 = Ctx {
            config: &c,
            keywords: "Ubuntu",
            categories: &[],
            result: &r,
            dot: None,
        };
        assert_eq!(
            render("{{ re_replace .Keywords \"(.).*\" \"$1\" }}", &cx2),
            "U"
        );
        // A broken pattern leaves the value alone instead of panicking.
        assert_eq!(
            render("{{ re_replace .Keywords \"[\" \"x\" }}", &cx2),
            "Ubuntu"
        );
    }

    #[test]
    fn or_returns_the_value_not_a_bool() {
        let c = BTreeMap::new();
        let r = BTreeMap::from([
            ("date_year".to_string(), String::new()),
            ("date_years".to_string(), "2025-01-02 00:00:00".to_string()),
        ]);
        let got = render(
            "{{ if or .Result.date_year .Result.date_years }}{{ or .Result.date_year .Result.date_years }}{{ else }}now{{ end }}",
            &ctx(&c, &r),
        );
        assert_eq!(got, "2025-01-02 00:00:00");
        assert_eq!(
            render(
                "{{ if or .Result.date_year .Result.date_years }}{{ or .Result.date_year .Result.date_years }}{{ else }}now{{ end }}",
                &ctx(&c, &BTreeMap::new())
            ),
            "now"
        );
    }

    #[test]
    fn title_falls_back_and_literals_survive() {
        let c = BTreeMap::new();
        let r = BTreeMap::from([("title_default".to_string(), "Ubuntu 24.04".to_string())]);
        let got = render(
            "{{ if .Result.title_optional }}{{ .Result.title_optional }}{{ else }}{{ .Result.title_default }}{{ end }}",
            &ctx(&c, &r),
        );
        assert_eq!(got, "Ubuntu 24.04");
        assert_eq!(render("cat/Movies", &ctx(&c, &r)), "cat/Movies");
        assert_eq!(
            render(
                "{{ join .Categories \",\" }}",
                &Ctx {
                    config: &c,
                    keywords: "",
                    categories: &["1".into(), "42".into()],
                    result: &r,
                    dot: None,
                }
            ),
            "1,42"
        );
    }
}
