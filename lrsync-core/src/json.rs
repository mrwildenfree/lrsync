//! Dependency-free JSON projection. Positions refer to the original JSON input.
use super::*;
const ROW_MEMBERS: &[&str] = &[
    "kind",
    "id",
    "title",
    "label",
    "start",
    "end",
    "text",
    "confidence",
    "kept",
    "bpm",
    "meter",
    "target",
    "bindings",
    "parts",
    "groups",
    "relation",
    "targets",
    "intents",
    "role",
    "name",
    "members",
    "row",
];
const BINDING_MEMBERS: &[&str] = &["target", "start", "end", "confidence", "kept"];
const SCHEMA: &str = "https://lrsync.studio/spec/lrsync-v1.schema.json";
#[derive(Debug)]
pub struct JsonProjectionError(pub ParseError);
impl fmt::Display for JsonProjectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl std::error::Error for JsonProjectionError {}
type JResult<T> = Result<T, JsonProjectionError>;
#[derive(Debug)]
struct J {
    at: usize,
    value: V,
}
#[derive(Debug)]
enum V {
    Str(String),
    Num(String),
    Obj(Vec<(String, J)>),
    Arr(Vec<J>),
    Bool(bool),
    Null,
    Emitted(String, bool, bool),
}
struct Reader<'a> {
    s: &'a str,
    i: usize,
    nodes: usize,
    dsl_bytes: usize,
}
impl Reader<'_> {
    fn error(&self, code: &'static str, at: usize) -> JsonProjectionError {
        let prefix = &self.s[..at];
        JsonProjectionError(err(
            code,
            prefix.bytes().filter(|&b| b == b'\n').count() + 1,
            prefix.rsplit('\n').next().unwrap().chars().count() + 1,
        ))
    }
    fn ws(&mut self) {
        while self
            .s
            .as_bytes()
            .get(self.i)
            .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        {
            self.i += 1;
        }
    }
    fn ch(&mut self, c: u8) -> JResult<()> {
        self.ws();
        if self.s.as_bytes().get(self.i) != Some(&c) {
            return Err(self.error("E_JSON_SYNTAX", self.i));
        }
        self.i += 1;
        Ok(())
    }
    fn hex(&mut self) -> JResult<u32> {
        let at = self.i;
        let mut n = 0;
        for _ in 0..4 {
            let c = self
                .s
                .get(self.i..)
                .and_then(|s| s.chars().next())
                .ok_or_else(|| self.error("E_JSON_ESCAPE", at))?;
            n = n * 16
                + c.to_digit(16)
                    .ok_or_else(|| self.error("E_JSON_ESCAPE", self.i))?;
            self.i += c.len_utf8();
        }
        Ok(n)
    }
    fn string(&mut self) -> JResult<String> {
        self.ch(b'"')?;
        let mut out = String::new();
        loop {
            let at = self.i;
            let c = self.s[self.i..]
                .chars()
                .next()
                .ok_or_else(|| self.error("E_JSON_SYNTAX", at))?;
            self.i += c.len_utf8();
            if c == '"' {
                return Ok(out);
            }
            let escaped = c == '\\';
            let c = if escaped {
                let e = self.s[self.i..]
                    .chars()
                    .next()
                    .ok_or_else(|| self.error("E_JSON_ESCAPE", at))?;
                self.i += e.len_utf8();
                match e {
                    '"' | '\\' | '/' => e,
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'u' => {
                        let mut n = self.hex()?;
                        if (0xD800..=0xDBFF).contains(&n) {
                            if !self.s[self.i..].starts_with("\\u") {
                                return Err(self.error("E_JSON_ESCAPE", at));
                            }
                            self.i += 2;
                            let low = self.hex()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err(self.error("E_JSON_ESCAPE", at));
                            }
                            n = 0x10000 + (n - 0xD800) * 1024 + low - 0xDC00;
                        }
                        char::from_u32(n).ok_or_else(|| self.error("E_JSON_ESCAPE", at))?
                    }
                    _ => return Err(self.error("E_JSON_ESCAPE", at)),
                }
            } else {
                c
            };
            // DSL permits escaped LF (context checked later) and bidi controls only.
            if forbidden(c)
                && !(escaped
                    && (c == '\n' || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')))
            {
                return Err(self.error("E_JSON_SCALAR", at));
            }
            if out.len() + c.len_utf8() > 16_384 {
                return Err(self.error("E_PHYSICAL_LINE_LIMIT", at));
            }
            out.push(c);
        }
    }
    fn value(&mut self, depth: usize, shape: &str) -> JResult<J> {
        self.ws();
        let at = self.i;
        self.nodes += 1;
        if self.nodes > 16_384 {
            return Err(self.error("E_PAYLOAD_LIMIT", at));
        }
        if depth > 8 {
            return Err(self.error("E_JSON_DEPTH", at));
        }
        // Check the expected production before allocating any descendants.
        let expected = match shape {
            "root" | "meta" | "row" | "binding" | "group" => b'{',
            "meta[]" | "rows" | "bindings" | "groups" | "tokens" | "targets" | "parts"
            | "intents" | "members" => b'[',
            "start" | "end" | "offset" => b'0',
            "kept" => b't',
            _ => b'"',
        };
        let first = self.s.as_bytes().get(self.i).copied();
        if first.is_none()
            || first.is_some_and(|b| {
                !matches!(
                    b,
                    b'{' | b'[' | b'"' | b'-' | b'0'..=b'9' | b't' | b'f' | b'n'
                )
            })
        {
            return Err(self.error("E_JSON_SYNTAX", at));
        }
        if !match expected {
            b'0' => first.is_some_and(|b| b == b'-' || b.is_ascii_digit()),
            b't' => matches!(first, Some(b't' | b'f')),
            b => first == Some(b),
        } {
            return Err(self.error(
                if matches!(shape, "part" | "parts") {
                    "E_JSON_VALUE"
                } else if shape == "version" {
                    "E_JSON_VERSION"
                } else if expected == b'0' {
                    "E_JSON_TIME"
                } else {
                    "E_JSON_TYPE"
                },
                at,
            ));
        }
        let value = match self.s.as_bytes().get(self.i) {
            Some(b'"') => V::Str(self.string()?),
            Some(b'{') => {
                self.i += 1;
                self.ws();
                let mut pairs = Vec::new();
                if self.s.as_bytes().get(self.i) != Some(&b'}') {
                    loop {
                        self.ws();
                        let key_at = self.i;
                        let key = self.string()?;
                        if pairs.iter().any(|(k, _)| k == &key) {
                            return Err(self.error("E_JSON_DUPLICATE", key_at));
                        }
                        self.ch(b':')?;
                        self.ws();
                        let allowed: &[&str] = match shape {
                            "root" => &["$schema", "version", "meta", "rows"],
                            "meta" => &["key", "value"],
                            "row" => ROW_MEMBERS,
                            "binding" => BINDING_MEMBERS,
                            "group" => &["target", "tokens", "kind", "id"],
                            _ => unreachable!(),
                        };
                        if !allowed.contains(&key.as_str()) {
                            return Err(self.error("E_JSON_MEMBER", self.i));
                        }
                        let child = if shape == "root" && key == "meta" {
                            "meta[]"
                        } else {
                            key.as_str()
                        };
                        // `row` as a member is a string, as a context an object.
                        let child = if child == "row" { "string" } else { child };
                        let v = self.value(depth + 1, child)?;
                        pairs.push((key, v));
                        self.ws();
                        if self.s.as_bytes().get(self.i) != Some(&b',') {
                            break;
                        }
                        self.i += 1;
                    }
                }
                self.ch(b'}')?;
                V::Obj(pairs)
            }
            Some(b'[') => {
                self.i += 1;
                self.ws();
                let mut items = Vec::new();
                let streaming = matches!(shape, "rows" | "meta[]");
                let mut emitted = String::new();
                let mut opaque = false;
                let mut known = false;
                if self.s.as_bytes().get(self.i) != Some(&b']') {
                    loop {
                        let item = match shape {
                            "meta[]" => "meta",
                            "rows" => "row",
                            "bindings" => "binding",
                            "groups" => "group",
                            "parts" => "part",
                            _ => "string",
                        };
                        if streaming {
                            self.nodes = 0;
                        }
                        let value = self.value(depth + 1, item)?;
                        if streaming {
                            let text = if shape == "meta[]" {
                                emit_meta(self, &value)?
                            } else {
                                let (text, is_opaque) = emit_row(self, &value)?;
                                opaque |= is_opaque;
                                known |= !is_opaque;
                                text
                            };
                            self.dsl_bytes += text.len() + 1;
                            if self.dsl_bytes > 1_048_576 {
                                return Err(self.error("E_PAYLOAD_LIMIT", 0));
                            }
                            append_dsl(self, &mut emitted, &text, value.at)?;
                        } else {
                            items.push(value);
                        }
                        self.ws();
                        if self.s.as_bytes().get(self.i) != Some(&b',') {
                            break;
                        }
                        self.i += 1;
                    }
                }
                self.ch(b']')?;
                if streaming {
                    V::Emitted(emitted, opaque, known)
                } else {
                    V::Arr(items)
                }
            }
            Some(b'-' | b'0'..=b'9') => {
                let start = self.i;
                if self.s.as_bytes().get(self.i) == Some(&b'-') {
                    self.i += 1;
                }
                if self.s.as_bytes().get(self.i) == Some(&b'0') {
                    self.i += 1;
                } else {
                    let begin = self.i;
                    while self
                        .s
                        .as_bytes()
                        .get(self.i)
                        .is_some_and(u8::is_ascii_digit)
                    {
                        self.i += 1;
                    }
                    if self.i == begin {
                        return Err(self.error("E_JSON_SYNTAX", start));
                    }
                }
                for marker in *b".e" {
                    if self
                        .s
                        .as_bytes()
                        .get(self.i)
                        .is_some_and(|b| *b == marker || marker == b'e' && *b == b'E')
                    {
                        self.i += 1;
                        if marker == b'e'
                            && self
                                .s
                                .as_bytes()
                                .get(self.i)
                                .is_some_and(|b| matches!(b, b'+' | b'-'))
                        {
                            self.i += 1;
                        }
                        let begin = self.i;
                        while self
                            .s
                            .as_bytes()
                            .get(self.i)
                            .is_some_and(u8::is_ascii_digit)
                        {
                            self.i += 1;
                        }
                        if self.i == begin {
                            return Err(self.error("E_JSON_SYNTAX", self.i));
                        }
                    }
                }
                V::Num(self.s[start..self.i].into())
            }
            _ => {
                let (word, value) = [
                    ("true", V::Bool(true)),
                    ("false", V::Bool(false)),
                    ("null", V::Null),
                ]
                .into_iter()
                .find(|(word, _)| self.s[self.i..].starts_with(word))
                .ok_or_else(|| self.error("E_JSON_SYNTAX", at))?;
                self.i += word.len();
                value
            }
        };
        if shape == "version" {
            if let V::Str(v) = &value {
                self.dsl_bytes += v.len();
            }
            if self.dsl_bytes > 1_048_576 {
                return Err(self.error("E_PAYLOAD_LIMIT", 0));
            }
        }
        Ok(J { at, value })
    }
    fn obj<'a>(
        &self,
        j: &'a J,
        allowed: &[&str],
        required: &[&str],
    ) -> JResult<&'a Vec<(String, J)>> {
        let V::Obj(v) = &j.value else {
            return Err(self.error("E_JSON_TYPE", j.at));
        };
        for (k, val) in v {
            if !allowed.contains(&k.as_str()) {
                return Err(self.error("E_JSON_MEMBER", val.at));
            }
        }
        for k in required {
            if !v.iter().any(|(key, _)| key == k) {
                return Err(self.error("E_JSON_MISSING", j.at));
            }
        }
        Ok(v)
    }
    fn string_value<'a>(&self, j: &'a J) -> JResult<&'a str> {
        if let V::Str(s) = &j.value {
            Ok(s)
        } else {
            Err(self.error("E_JSON_TYPE", j.at))
        }
    }
    fn arr<'a>(&self, j: &'a J) -> JResult<&'a Vec<J>> {
        if let V::Arr(v) = &j.value {
            Ok(v)
        } else {
            Err(self.error("E_JSON_TYPE", j.at))
        }
    }
    fn time(&self, j: &J) -> JResult<u32> {
        let V::Num(s) = &j.value else {
            return Err(self.error("E_JSON_TIME", j.at));
        };
        if !unsigned(s) {
            return Err(self.error("E_JSON_TIME", j.at));
        }
        s.parse::<u32>()
            .ok()
            .filter(|n| *n <= 999999999)
            .ok_or_else(|| self.error("E_JSON_TIME", j.at))
    }
}
fn get<'a>(v: &'a [(String, J)], key: &str) -> &'a J {
    &v.iter().find(|(k, _)| k == key).unwrap().1
}
fn optional<'a>(v: &'a [(String, J)], key: &str) -> Option<&'a J> {
    v.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}
pub(super) fn jq(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {
                out.push_str(&format!("\\u{:04X}", c as u32))
            }
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
fn object(fields: Vec<(&str, String)>) -> String {
    format!(
        "{{{}}}",
        fields
            .into_iter()
            .map(|(k, v)| format!("{}:{v}", jq(k)))
            .collect::<Vec<_>>()
            .join(",")
    )
}
fn array(items: Vec<String>) -> String {
    format!("[{}]", items.join(","))
}
fn field(k: &'static str, v: &str) -> (&'static str, String) {
    (k, jq(v))
}
pub(super) fn row_json(row: &str) -> String {
    let (tokens, _) = lex(row, 1).expect("validated canonical row");
    let t: Vec<&str> = tokens.iter().map(|t| t.value.as_str()).collect();
    let mut f = vec![];
    match t[0] {
        "section" => {
            f.extend([field("kind", "section"), field("id", t[1])]);
            if t.len() > 2 {
                f.push(field("title", t[2]));
            }
        }
        "slices" => {
            f.extend([field("kind", "slices"), field("target", t[1])]);
            f.push(("parts", array(t[2..].iter().map(|s| jq(s)).collect())));
        }
        "tempo" => f.extend([
            field("kind", "tempo"),
            ("start", t[1].parse::<u32>().unwrap().to_string()),
            field("bpm", t[2]),
            field("meter", t[3]),
        ]),
        "sync" => {
            f.extend([field("kind", "sync"), field("target", t[1])]);
            f.push((
                "bindings",
                array(
                    t[2..]
                        .iter()
                        .map(|s| {
                            let (target, kept, timing) = binding_parts(s).unwrap();
                            let (range, confidence) = binding_time(timing);
                            let (a, b) = range.split_once("..").unwrap();
                            let mut bnd = vec![
                                field("target", target),
                                ("start", a.parse::<u32>().unwrap().to_string()),
                                ("end", b.parse::<u32>().unwrap().to_string()),
                            ];
                            if kept {
                                bnd.push(("kept", "true".into()));
                            }
                            if let Some(c) = confidence {
                                bnd.push(field("confidence", c));
                            }
                            object(bnd)
                        })
                        .collect(),
                ),
            ));
        }
        "expr" => {
            f.push(field("kind", "expr"));
            let mut groups = Vec::new();
            let mut i = 1;
            while i < t.len() {
                let target = t[i];
                i += 1;
                let start = i;
                while i < t.len() && t[i].starts_with(['@', '+', '~']) {
                    i += 1;
                }
                groups.push(object(vec![
                    field("target", target),
                    ("tokens", array(t[start..i].iter().map(|s| jq(s)).collect())),
                ]));
            }
            f.push(("groups", array(groups)));
        }
        "rel" => f.extend([
            field("kind", "rel"),
            field("relation", t[1]),
            field("id", t[2]),
            ("targets", array(t[3..].iter().map(|s| jq(s)).collect())),
        ]),
        "voice" => {
            let mut members = Vec::new();
            let mut i = 4;
            while t.get(i) == Some(&"voice") {
                members.push(jq(t[i + 1]));
                i += 2;
            }
            let end = t[i..]
                .iter()
                .position(|t| t.starts_with('~'))
                .map_or(t.len(), |j| i + j);
            f.extend([
                field("kind", "voice"),
                field("id", t[1]),
                field("role", t[2]),
                field("name", t[3]),
                ("members", array(members)),
                ("targets", array(t[i..end].iter().map(|s| jq(s)).collect())),
                ("intents", array(t[end..].iter().map(|s| jq(s)).collect())),
            ]);
        }
        "group-order" => {
            f.extend([
                field("kind", "group-order"),
                (
                    "groups",
                    array(
                        t[1..]
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|p| object(vec![field("kind", p[0]), field("id", p[1])]))
                            .collect(),
                    ),
                ),
            ]);
        }
        "stage" => {
            let end = t[2..]
                .iter()
                .position(|t| t.starts_with('~'))
                .map_or(t.len(), |i| i + 2);
            f.extend([
                field("kind", "stage"),
                field("id", t[1]),
                ("targets", array(t[2..end].iter().map(|s| jq(s)).collect())),
                ("intents", array(t[end..].iter().map(|s| jq(s)).collect())),
            ]);
        }
        s if s.starts_with("x-") => f.extend([field("kind", "x"), field("row", row)]),
        _ => {
            f.extend([field("kind", "line"), field("label", t[0])]);
            if t.len() == 2 {
                f.push(field("text", t[1]));
            } else {
                let kept_range = t[1].strip_prefix('=');
                let (a, b) = kept_range.unwrap_or(t[1]).split_once("..").unwrap();
                f.extend([
                    ("start", a.parse::<u32>().unwrap().to_string()),
                    ("end", b.parse::<u32>().unwrap().to_string()),
                    field("text", t[2]),
                ]);
                if kept_range.is_some() {
                    f.push(("kept", "true".into()));
                }
                if t.len() > 3 {
                    f.push(field("confidence", t[3]));
                }
            }
        }
    }
    object(f)
}
pub(super) fn metadata_json(d: &Document) -> String {
    array(
        d.meta
            .iter()
            .map(|(k, v)| object(vec![field("key", k), field("value", v)]))
            .collect(),
    )
}
pub fn to_json_projection(d: &Document) -> JResult<String> {
    let canonical = canonicalize(d);
    let rows = if d.has_forward_content() {
        canonical
            .split_terminator('\n')
            .skip(1)
            .map(|r| object(vec![field("kind", "opaque"), field("row", r)]))
            .collect()
    } else {
        canonical
            .lines()
            .skip(1)
            .filter(|r| !r.starts_with("meta "))
            .map(row_json)
            .collect()
    };
    Ok(object(vec![
        field("$schema", SCHEMA),
        field("version", d.header.strip_prefix("lrsync v").unwrap()),
        (
            "meta",
            if d.has_forward_content() {
                "[]".into()
            } else {
                metadata_json(d)
            },
        ),
        ("rows", array(rows)),
    ]))
}
// These checks validate lexical productions; document reference/range checks remain
// with the DSL validator. No unquoted user string reaches a splice unchecked.
fn line_label(s: &str) -> bool {
    s.strip_prefix('l').is_some_and(positive)
}
fn pointer_lexeme(s: &str) -> bool {
    fn atom(s: &str) -> bool {
        if identifier(s) {
            return true;
        }
        let mut parts = s.split('.');
        line_label(parts.next().unwrap_or("")) && parts.clone().count() <= 2 && parts.all(positive)
    }
    if let Some((a, b)) = s.split_once("..") {
        atom(a) && atom(b)
    } else {
        atom(s)
    }
}
// Only one bounded row tree is live at a time, independent of input row count.
fn check_row(r: &Reader<'_>, text: &str, at: usize) -> JResult<()> {
    if text.len() > 16_384 {
        return Err(r.error("E_PHYSICAL_LINE_LIMIT", at));
    }
    Ok(())
}
fn append_dsl(r: &Reader<'_>, out: &mut String, text: &str, _at: usize) -> JResult<()> {
    if out.len() + text.len() + 1 > 1_048_576 {
        return Err(r.error("E_PAYLOAD_LIMIT", 0));
    }
    out.push_str(text);
    out.push('\n');
    Ok(())
}
fn emit_meta(r: &Reader<'_>, entry: &J) -> JResult<String> {
    let m = r.obj(entry, &["key", "value"], &["key", "value"])?;
    let key = r.string_value(get(m, "key"))?;
    if !identifier(key) {
        return Err(r.error("E_JSON_VALUE", get(m, "key").at));
    }
    let text = format!("meta {key} {}", quote(r.string_value(get(m, "value"))?));
    check_row(r, &text, entry.at)?;
    Ok(text)
}
fn checked_string<'a>(
    r: &Reader<'_>,
    value: &'a J,
    valid: impl FnOnce(&str) -> bool,
) -> JResult<&'a str> {
    let text = r.string_value(value)?;
    if valid(text) {
        Ok(text)
    } else {
        Err(r.error("E_JSON_VALUE", value.at))
    }
}

fn emit_row(r: &Reader<'_>, row: &J) -> JResult<(String, bool)> {
    let initial = r.obj(row, ROW_MEMBERS, &["kind"])?;
    let kind = r.string_value(get(initial, "kind"))?;
    let (allowed, required): (&[&str], &[&str]) = match kind {
        "section" => (&["kind", "id", "title"], &["kind", "id"]),
        "line" => (
            &[
                "kind",
                "label",
                "start",
                "end",
                "text",
                "confidence",
                "kept",
            ],
            &["kind", "label", "text"],
        ),
        "tempo" => (
            &["kind", "start", "bpm", "meter"],
            &["kind", "start", "bpm", "meter"],
        ),
        "sync" => (
            &["kind", "target", "bindings"],
            &["kind", "target", "bindings"],
        ),
        "slices" => (&["kind", "target", "parts"], &["kind", "target", "parts"]),
        "expr" => (&["kind", "groups"], &["kind", "groups"]),
        "rel" => (
            &["kind", "relation", "id", "targets"],
            &["kind", "relation", "id", "targets"],
        ),
        "voice" => {
            let fields = &[
                "kind", "id", "role", "name", "members", "targets", "intents",
            ];
            (fields, fields)
        }
        "group-order" => (&["kind", "groups"], &["kind", "groups"]),
        "stage" => (
            &["kind", "id", "targets", "intents"],
            &["kind", "id", "targets", "intents"],
        ),
        "x" | "opaque" => (&["kind", "row"], &["kind", "row"]),
        _ => return Err(r.error("E_JSON_VALUE", get(initial, "kind").at)),
    };
    let o = r.obj(row, allowed, required)?;
    let strf = |key| r.string_value(get(o, key));
    let bare = |key| -> JResult<&str> {
        let s = strf(key)?;
        let valid = match key {
            "label" | "target" => line_label(s),
            "id" | "relation" => identifier(s),
            _ => false,
        };
        if valid {
            Ok(s)
        } else {
            Err(r.error("E_JSON_VALUE", get(o, key).at))
        }
    };
    let is_kept = |o: &[(String, J)]| -> JResult<bool> {
        if let Some(j) = optional(o, "kept") {
            if !matches!(j.value, V::Bool(true)) {
                return Err(r.error("E_JSON_VALUE", j.at));
            }
            if let Some(confidence) = optional(o, "confidence") {
                return Err(r.error("E_JSON_VALUE", confidence.at));
            }
            return Ok(true);
        }
        Ok(false)
    };
    let conf = |o: &[(String, J)]| -> JResult<String> {
        optional(o, "confidence")
            .map(|j| {
                let c = r.string_value(j)?;
                if !number(c) {
                    return Err(r.error("E_JSON_VALUE", j.at));
                }
                Ok(c.to_string())
            })
            .transpose()
            .map(|c| c.unwrap_or_default())
    };
    let text = match kind {
        "section" => format!(
            "section {}{}",
            bare("id")?,
            optional(o, "title")
                .map(|j| r.string_value(j).map(|s| format!(" {}", quote(s))))
                .transpose()?
                .unwrap_or_default()
        ),
        "line" if optional(o, "start").is_none() && optional(o, "end").is_none() => {
            if let Some(status) = optional(o, "kept").or_else(|| optional(o, "confidence")) {
                return Err(r.error("E_JSON_VALUE", status.at));
            }
            untimed_row(bare("label")?, strf("text")?)
        }
        "line" => {
            let (Some(start), Some(end)) = (optional(o, "start"), optional(o, "end")) else {
                return Err(r.error("E_JSON_MISSING", row.at));
            };
            let marker = if is_kept(o)? { "=" } else { "" };
            let c = conf(o)?;
            format!(
                "{} {marker}{:06}..{:06} {}{}",
                bare("label")?,
                r.time(start)?,
                r.time(end)?,
                quote(strf("text")?),
                if c.is_empty() {
                    String::new()
                } else {
                    format!(" {c}")
                }
            )
        }
        "slices" => {
            let target = strf("target")?;
            if !pointer_lexeme(target) {
                return Err(r.error("E_JSON_VALUE", get(o, "target").at));
            }
            let mut s = format!("slices {target}");
            let parts = r.arr(get(o, "parts"))?;
            if parts.is_empty() {
                return Err(r.error("E_JSON_VALUE", get(o, "parts").at));
            }
            for e in parts {
                let part = r
                    .string_value(e)
                    .map_err(|_| r.error("E_JSON_VALUE", e.at))?;
                if part.is_empty() {
                    return Err(r.error("E_JSON_VALUE", e.at));
                }
                s.push_str(&format!(" {}", quote(part)));
            }
            s
        }
        "tempo" => {
            let start = r.time(get(o, "start"))?;
            let bpm = strf("bpm")?;
            let time_signature = strf("meter")?;
            if milli_bpm(bpm).is_none() {
                return Err(r.error("E_JSON_VALUE", get(o, "bpm").at));
            }
            if meter(time_signature).is_none() {
                return Err(r.error("E_JSON_VALUE", get(o, "meter").at));
            }
            format!("tempo {start:06} {bpm} {time_signature}")
        }
        "sync" => {
            let mut s = format!("sync {}", bare("target")?);
            for b in r.arr(get(o, "bindings"))? {
                let b = r.obj(b, BINDING_MEMBERS, &["target", "start", "end"])?;
                let target = r.string_value(get(b, "target"))?;
                if !{
                    let a: Vec<_> = target.split('.').collect();
                    a.len() <= 2 && a.iter().all(|s| positive(s))
                } {
                    return Err(r.error("E_JSON_VALUE", get(b, "target").at));
                }
                let separator = if is_kept(b)? { '=' } else { ':' };
                let c = conf(b)?;
                s.push_str(&format!(
                    " {target}{separator}{:06}..{:06}{}",
                    r.time(get(b, "start"))?,
                    r.time(get(b, "end"))?,
                    if c.is_empty() {
                        String::new()
                    } else {
                        format!("({c})")
                    }
                ));
                check_row(r, &s, row.at)?;
            }
            s
        }
        "expr" => {
            let mut s = String::from("expr");
            for g in r.arr(get(o, "groups"))? {
                let g = r.obj(g, &["target", "tokens"], &["target", "tokens"])?;
                let target = r.string_value(get(g, "target"))?;
                if !pointer_lexeme(target) {
                    return Err(r.error("E_JSON_VALUE", get(g, "target").at));
                }
                s.push(' ');
                s.push_str(target);
                for t in r.arr(get(g, "tokens"))? {
                    let token = r.string_value(t)?;
                    if !token.starts_with(['@', '+', '~'])
                        || token
                            .chars()
                            .any(|c| c.is_whitespace() || matches!(c, '"' | '\\' | '#'))
                    {
                        return Err(r.error("E_JSON_VALUE", t.at));
                    }
                    let (ts, _) = lex(token, 1).map_err(|_| r.error("E_JSON_VALUE", t.at))?;
                    expression_tokens(&ts, 1, 1, false)
                        .map_err(|_| r.error("E_JSON_VALUE", t.at))?;
                    s.push(' ');
                    s.push_str(token);
                    check_row(r, &s, row.at)?;
                }
            }
            s
        }
        "rel" => {
            let mut s = format!("rel {} {}", bare("relation")?, bare("id")?);
            for t in r.arr(get(o, "targets"))? {
                let target = r.string_value(t)?;
                if !pointer_lexeme(target) {
                    return Err(r.error("E_JSON_VALUE", t.at));
                }
                s.push(' ');
                s.push_str(target);
                check_row(r, &s, row.at)?;
            }
            s
        }
        "group-order" => {
            let mut s = String::from("group-order");
            let refs = r.arr(get(o, "groups"))?;
            if refs.is_empty() {
                return Err(r.error("E_JSON_VALUE", get(o, "groups").at));
            }
            for reference in refs {
                let reference = r.obj(reference, &["kind", "id"], &["kind", "id"])?;
                let kind = checked_string(r, get(reference, "kind"), |s| {
                    voices::GROUP_KINDS.contains(&s)
                })?;
                let id = checked_string(r, get(reference, "id"), identifier)?;
                s.push_str(&format!(" {kind} {id}"));
                check_row(r, &s, row.at)?;
            }
            s
        }
        "stage" | "voice" => {
            let is_voice = kind == "voice";
            let mut s = if is_voice {
                let id = checked_string(r, get(o, "id"), identifier)?;
                let role = checked_string(r, get(o, "role"), |s| voices::ROLES.contains(&s))?;
                let name =
                    checked_string(r, get(o, "name"), |s| !s.is_empty() && !s.contains('\n'))?;
                let mut s = format!("voice {id} {role} {}", quote(name));
                for member in r.arr(get(o, "members"))? {
                    let id = checked_string(r, member, identifier)?;
                    s.push_str(&format!(" voice {id}"));
                    check_row(r, &s, row.at)?;
                }
                s
            } else {
                format!("stage {}", bare("id")?)
            };
            let targets = r.arr(get(o, "targets"))?;
            if !is_voice && targets.is_empty() {
                return Err(r.error("E_JSON_VALUE", get(o, "targets").at));
            }
            for t in targets {
                let target = r.string_value(t)?;
                if !(if is_voice {
                    voices::target_lexeme(target)
                } else {
                    pointer_lexeme(target)
                }) {
                    return Err(r.error("E_JSON_VALUE", t.at));
                }
                s.push_str(&format!(" {target}"));
                check_row(r, &s, row.at)?;
            }
            for t in r.arr(get(o, "intents"))? {
                let token = r.string_value(t)?;
                if !token.starts_with('~')
                    || token
                        .chars()
                        .any(|c| c.is_whitespace() || matches!(c, '"' | '\\' | '#'))
                {
                    return Err(r.error("E_JSON_VALUE", t.at));
                }
                let (ts, _) = lex(token, 1).map_err(|_| r.error("E_JSON_VALUE", t.at))?;
                expression_tokens(&ts, 1, 1, false).map_err(|_| r.error("E_JSON_VALUE", t.at))?;
                s.push_str(&format!(" {token}"));
                check_row(r, &s, row.at)?;
            }
            s
        }
        _ => {
            let raw = strf("row")?;
            if raw.contains(['\n', '\r']) {
                return Err(r.error("E_JSON_VALUE", get(o, "row").at));
            }
            if kind == "x" && !raw.starts_with("x-") {
                return Err(r.error("E_JSON_VALUE", get(o, "row").at));
            }
            if kind == "x" {
                let (_, complete) =
                    lex(raw, 1).map_err(|_| r.error("E_JSON_VALUE", get(o, "row").at))?;
                if complete != raw || raw.chars().any(forbidden) {
                    return Err(r.error("E_JSON_VALUE", get(o, "row").at));
                }
            }
            raw.into()
        }
    };
    check_row(r, &text, row.at)?;
    Ok((text, kind == "opaque"))
}
pub fn from_json_projection(s: &str) -> JResult<Document> {
    let mut r = Reader {
        s,
        i: 0,
        nodes: 0,
        dsl_bytes: 9,
    };
    if s.len() > 67_108_864 {
        return Err(r.error("E_PAYLOAD_LIMIT", 0));
    }
    let j = r.value(0, "root")?;
    r.ws();
    if r.i != s.len() {
        return Err(r.error("E_JSON_SYNTAX", r.i));
    }
    let root = r.obj(
        &j,
        &["$schema", "version", "meta", "rows"],
        &["$schema", "version", "meta", "rows"],
    )?;
    if r.string_value(get(root, "$schema"))? != SCHEMA {
        return Err(r.error("E_JSON_VALUE", get(root, "$schema").at));
    }
    let version_field = get(root, "version");
    let version = r.string_value(version_field)?;
    if !positive(version) {
        return Err(r.error("E_JSON_VERSION", version_field.at));
    }
    let mut dsl = format!("lrsync v{version}\n");
    let V::Emitted(meta, _, _) = &get(root, "meta").value else {
        unreachable!()
    };
    let V::Emitted(rows, opaque, known) = &get(root, "rows").value else {
        unreachable!()
    };
    if dsl.len() + meta.len() + rows.len() > 1_048_576 {
        return Err(r.error("E_PAYLOAD_LIMIT", 0));
    }
    dsl.push_str(meta);
    dsl.push_str(rows);
    let opaque = *opaque;
    if opaque && (*known || !meta.is_empty() || !decimal_cmp(version, READER_VERSION).is_gt()) {
        return Err(r.error("E_JSON_VALUE", j.at));
    }
    let d = parse(&dsl).map_err(|e| {
        if e.code == "E_VERSION" {
            return JsonProjectionError(e);
        }
        r.error(
            if e.code == "E_PAYLOAD_LIMIT" {
                "E_PAYLOAD_LIMIT"
            } else {
                "E_JSON_DSL"
            },
            if e.code == "E_PAYLOAD_LIMIT" {
                0
            } else {
                get(root, "rows").at
            },
        )
    })?;
    if !opaque && d.has_forward_content() {
        return Err(r.error("E_JSON_VALUE", get(root, "rows").at));
    }
    if opaque && !d.has_forward_content() {
        return Err(r.error("E_JSON_VALUE", get(root, "rows").at));
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defensive_depth_bound() {
        let mut reader = Reader {
            s: "{}",
            i: 0,
            nodes: 0,
            dsl_bytes: 9,
        };
        assert_eq!(reader.value(9, "root").unwrap_err().0.code, "E_JSON_DEPTH");
        assert!(reader.value(8, "root").is_ok());
    }
}
