//! Reference parser for the Charter grammar.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt,
    rc::Rc,
};
const EXPRESSION_PROFILES: &[&str] = &[
    "@normal",
    "@dense",
    "@staccato",
    "@legato",
    "@sustain",
    "@whisper",
    "@impact",
    "@float",
    "@tension",
    "@release",
    "@anthem",
];
const EXPRESSION_MODES: &[&str] = &[
    "+accent",
    "+impact",
    "+soft",
    "+whisper",
    "+shout",
    "+staccato",
    "+legato",
    "+tenuto",
    "+stretch",
    "+swell",
    "+fade",
    "+rise",
    "+fall",
    "+lift",
    "+drop",
    "+glide",
    "+pulse",
    "+jitter",
    "+echo",
    "+breath",
    "+adlib",
    "+backing",
    "+call",
    "+response",
    "+tension",
    "+release",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub code: &'static str,
    pub line: usize,
    pub column: usize,
    pub message: Option<Box<str>>,
    /// What only some diagnostics carry. One boxed slot keeps every diagnostic small: a document may hold a great many warnings (the peak budgets of `tests/allocation.rs`).
    pub detail: Option<Box<Detail>>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Detail {
    /// Offending input scalar, when reported by lyric import.
    Scalar(char),
    /// What an edit dropped (`W_EDIT_DROPPED`).
    Dropped(DroppedEditItem),
}
impl ParseError {
    /// Offending input scalar, when reported by lyric import.
    pub fn scalar(&self) -> Option<char> {
        match self.detail.as_deref() {
            Some(Detail::Scalar(c)) => Some(*c),
            _ => None,
        }
    }
    /// What an edit dropped, on a `W_EDIT_DROPPED` warning.
    pub fn dropped(&self) -> Option<&DroppedEditItem> {
        match self.detail.as_deref() {
            Some(Detail::Dropped(item)) => Some(item),
            _ => None,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedEditItem {
    pub kind: &'static str,
    pub pointer: String,
}
impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}:{}", self.code, self.line, self.column)?;
        if let Some(c) = self.scalar() {
            write!(f, ": U+{:04X}", c as u32)?;
        }
        if let Some(message) = &self.message {
            write!(f, ": {message}")?;
        }
        if let Some(item) = self.dropped() {
            write!(f, " ({} {})", item.kind, item.pointer)?;
        }
        Ok(())
    }
}
impl std::error::Error for ParseError {}
type R<T> = Result<T, ParseError>;
const PHYSICAL_LINE_LIMIT: usize = 16_384;

const fn err(code: &'static str, line: usize, column: usize) -> ParseError {
    ParseError {
        code,
        line,
        column,
        message: None,
        detail: None,
    }
}
const READER_VERSION: &str = "1";
const WORD_LIMIT: usize = 512;
#[derive(Debug, Clone, Copy)]
pub enum Tier {
    Core,
    Expression,
    Relation,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    header: String,
    preserved: Option<String>,
    warnings: Vec<ParseError>,
    meta: Vec<(String, String)>,
    body: Vec<String>,
    lines: Vec<Line>,
    sections: Vec<(String, Rc<str>)>,
    section_indices: HashMap<String, usize>,
    line_indices: HashMap<String, usize>,
    segments: Vec<Segment>,
    tempos: BTreeMap<u32, Tempo>,
    slices: HashMap<(usize, usize), Vec<usize>>,
    slice_prefix: HashMap<usize, Vec<usize>>,
    voice_data: Option<Box<voices::VoiceData>>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Tempo {
    milli_bpm: i64,
    beats: i64,
    unit: i64,
    line: usize,
    meter_column: usize,
    row: Box<str>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    label: String,
    key_label: Rc<str>,
    scope: Rc<str>,
    section_index: usize,
    timing_range: Option<(u32, u32)>,
    kept: bool,
    confidence: Option<Box<str>>,
    text: String,
    word_count: usize,
    needs_boundaries: bool,
}
impl Line {
    fn range(&self) -> Option<(u32, u32)> {
        self.timing_range
    }

    fn canonical_row(&self, timing: &str, kept: bool, confidence: Option<&str>) -> String {
        let marker = if kept { "=" } else { "" };
        let mut row = format!("{} {marker}{timing} {}", self.label, quote(&self.text));
        if let Some(confidence) = confidence {
            row.push(' ');
            row.push_str(confidence);
        }
        row
    }
}
#[cfg(test)]
mod line_timing_tests {
    use super::parse;

    #[test]
    fn line_range_distinguishes_untimed_from_zero_duration() {
        let document =
            parse("lrsync v1\nsection s1\nl1 \"ziv\"\nl2 000000..000000 \"mep\"\n").unwrap();
        assert_eq!(document.lines[0].range(), None);
        assert_eq!(document.lines[1].range(), Some((0, 0)));
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Segment {
    // Sync, expr, rel, voice, stage, group-order, extension.
    rank: u8,
    key: Key,
    // Word count <= 512 and line scalar count <= 16,384 bytes.
    units: u32,
    row: Box<str>,
}
impl Segment {
    fn expression_order(&self) -> (u16, u16, u32) {
        (self.key.word, self.key.slice, self.units)
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    label: Rc<str>,
    word: u16,
    slice: u16,
    section: u8,
}
impl Ord for Key {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        decimal_cmp(&self.label, &o.label)
            .then(self.word.cmp(&o.word))
            .then(self.slice.cmp(&o.slice))
            .then(self.section.cmp(&o.section))
    }
}
impl PartialOrd for Key {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
#[derive(Debug)]
struct Token {
    value: String,
    quoted: bool,
    col: usize,
}
fn decimal_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.len().cmp(&b.len()).then(a.cmp(b))
}
fn unsigned(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) && (s == "0" || !s.starts_with('0'))
}
fn positive(s: &str) -> bool {
    unsigned(s) && s != "0"
}
fn identifier(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        && !matches!(
            s,
            "lrsync"
                | "meta"
                | "section"
                | "slices"
                | "tempo"
                | "sync"
                | "expr"
                | "rel"
                | "voice"
                | "stage"
                | "group-order"
        )
        && !s
            .strip_prefix('l')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}
fn is_lyric_keyword(keyword: &str) -> bool {
    keyword.starts_with('l') && keyword.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
}
fn is_known_statement(keyword: &str) -> bool {
    matches!(
        keyword,
        "meta"
            | "section"
            | "slices"
            | "tempo"
            | "sync"
            | "expr"
            | "rel"
            | "voice"
            | "stage"
            | "group-order"
    ) || is_lyric_keyword(keyword)
        || keyword.starts_with("x-")
}
fn vendor(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
fn number(s: &str) -> bool {
    s == "0"
        || s == "1"
        || (s.len() == 3
            && s.starts_with('.')
            && s.as_bytes()[1..].iter().all(u8::is_ascii_digit)
            && s != ".00")
}
fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if bidi_control(c) => out.push_str(&format!("\\u{{{:X}}}", c as u32)),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
fn untimed_row(label: &str, text: &str) -> String {
    format!("{label} {}", quote(text))
}
fn noncharacter(c: char) -> bool {
    let n = c as u32;
    (0xFDD0..=0xFDEF).contains(&n) || n & 0xFFFF >= 0xFFFE
}
fn bidi_control(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}
fn forbidden(c: char) -> bool {
    c.is_control()
        || noncharacter(c)
        || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}')
        || bidi_control(c)
}
fn lex(row: &str, line: usize) -> R<(Vec<Token>, String)> {
    let mut out = Vec::new();
    let raw = lex_into(row, line, &mut out)?;
    Ok((out, raw))
}
fn lex_into(row: &str, line: usize, out: &mut Vec<Token>) -> R<String> {
    let chars: Vec<char> = row.chars().collect();
    let mut i = 0;
    let mut stop = chars.len();
    while i < chars.len() {
        if chars[i] == '#' {
            for (j, &c) in chars.iter().enumerate().skip(i) {
                if forbidden(c) {
                    return Err(err(
                        if c == '\r' {
                            "E_LINE_ENDING"
                        } else {
                            "E_CONTROL"
                        },
                        line,
                        j + 1,
                    ));
                }
            }
            if i + 1 < chars.len() && chars[chars.len() - 1].is_whitespace() {
                return Err(err("E_WHITESPACE", line, chars.len()));
            }
            stop = i;
            break;
        }
        if chars[i] == ' ' || chars[i] == '\t' {
            return Err(err("E_WHITESPACE", line, i + 1));
        }
        let col = i + 1;
        let quoted = chars[i] == '"';
        let mut v = String::new();
        if quoted {
            i += 1;
            let mut closed = false;
            while i < chars.len() {
                let c = chars[i];
                i += 1;
                if c == '"' {
                    closed = true;
                    break;
                }
                if c == '\\' {
                    let Some(&e) = chars.get(i) else {
                        return Err(err("E_ESCAPE", line, i));
                    };
                    i += 1;
                    match e {
                        '"' | '\\' => v.push(e),
                        'n' => v.push('\n'),
                        'u' => {
                            if chars.get(i) != Some(&'{') {
                                return Err(err("E_ESCAPE", line, i));
                            }
                            i += 1;
                            let start = i;
                            while chars
                                .get(i)
                                .is_some_and(|c| c.is_ascii_digit() || ('A'..='F').contains(c))
                            {
                                i += 1
                            }
                            if i == start || i - start > 6 || chars.get(i) != Some(&'}') {
                                return Err(err("E_ESCAPE", line, i + 1));
                            }
                            let h: String = chars[start..i].iter().collect();
                            let c = u32::from_str_radix(&h, 16)
                                .ok()
                                .and_then(char::from_u32)
                                .ok_or_else(|| err("E_ESCAPE", line, start + 1))?;
                            if c.is_control()
                                || noncharacter(c)
                                || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}')
                            {
                                return Err(err("E_ESCAPE", line, start + 1));
                            }
                            v.push(c);
                            i += 1
                        }
                        _ => return Err(err("E_ESCAPE", line, i)),
                    }
                } else {
                    if forbidden(c) {
                        return Err(err(
                            if c == '\r' {
                                "E_LINE_ENDING"
                            } else {
                                "E_CONTROL"
                            },
                            line,
                            i,
                        ));
                    }
                    v.push(c)
                }
            }
            if !closed {
                return Err(err("E_STRING", line, col));
            }
        } else {
            while i < chars.len() && chars[i] != ' ' && chars[i] != '#' {
                if forbidden(chars[i]) {
                    return Err(err(
                        match chars[i] {
                            '\r' => "E_LINE_ENDING",
                            '\t' => "E_WHITESPACE",
                            _ => "E_CONTROL",
                        },
                        line,
                        i + 1,
                    ));
                }
                v.push(chars[i]);
                i += 1
            }
        }
        out.push(Token {
            value: v,
            quoted,
            col,
        });
        if i < chars.len() {
            if chars[i] == '#' {
                continue;
            }
            if chars[i] != ' ' {
                return Err(err(
                    match chars[i] {
                        '\r' => "E_LINE_ENDING",
                        '\t' => "E_WHITESPACE",
                        c if forbidden(c) => "E_CONTROL",
                        _ => "E_SYNTAX",
                    },
                    line,
                    i + 1,
                ));
            }
            i += 1;
            if i == chars.len() {
                return Err(err("E_WHITESPACE", line, i));
            }
        }
    }
    Ok(chars[..stop]
        .iter()
        .collect::<String>()
        .trim_end_matches(' ')
        .to_owned())
}

fn ms(s: &str, line: usize, col: usize) -> R<u32> {
    if !(6..=9).contains(&s.len())
        || !s.bytes().all(|c| c.is_ascii_digit())
        || (s.len() > 6 && s.starts_with('0'))
    {
        return Err(err("E_TIME", line, col));
    }
    s.parse().map_err(|_| err("E_TIME", line, col))
}
fn milli_bpm(s: &str) -> Option<i64> {
    let (whole, fraction) = s.split_once('.').unwrap_or((s, ""));
    if !(2..=3).contains(&whole.len()) || !unsigned(whole) {
        return None;
    }
    let mut value = whole.parse::<i64>().ok()? * 1_000;
    if s.contains('.') {
        if !(1..=3).contains(&fraction.len())
            || !fraction.bytes().all(|b| b.is_ascii_digit())
            || fraction.ends_with('0')
        {
            return None;
        }
        value += fraction.parse::<i64>().ok()? * [100, 10, 1][fraction.len() - 1];
    }
    (20_000..=400_000).contains(&value).then_some(value)
}
fn meter(s: &str) -> Option<(i64, i64)> {
    let (beats, unit) = s.split_once('/')?;
    if beats.len() > 2 || !positive(beats) || !matches!(unit, "2" | "4" | "8" | "16") {
        return None;
    }
    let beats = beats.parse::<i64>().ok()?;
    (beats <= 32).then(|| (beats, unit.parse().unwrap()))
}
fn binding_parts(s: &str) -> Option<(&str, bool, &str)> {
    let (target, timing) = s.split_once([':', '='])?;
    Some((target, s.as_bytes()[target.len()] == b'=', timing))
}
fn binding_time(s: &str) -> (&str, Option<&str>) {
    s.split_once('(').map_or((s, None), |(time, confidence)| {
        (time, Some(&confidence[..confidence.len() - 1]))
    })
}
fn range(s: &str, line: usize, col: usize) -> R<(u32, u32)> {
    let (a, b) = s.split_once("..").ok_or_else(|| err("E_TIME", line, col))?;
    let start = ms(a, line, col)?;
    let end = ms(b, line, col + a.len() + 2)?;
    if end < start {
        return Err(err("E_RANGE", line, col));
    }
    Ok((start, end))
}
fn word_spans(text: &str) -> impl Iterator<Item = (&str, usize, usize)> {
    text.split(' ')
        .scan(0, |offset, word| {
            let start = *offset;
            let end = start + word.chars().count();
            *offset = end + 1;
            Some((word, start, end))
        })
        .filter(|(word, _, _)| !word.is_empty())
}
fn boundaries(s: &str) -> bool {
    s.chars().any(|c|matches!(c as u32,0x0e00..=0x0e7f|0x3040..=0x30ff|0x3400..=0x4dbf|0x4e00..=0x9fff|0xac00..=0xd7af|0xf900..=0xfaff|0x20000..=0x323af))
}
fn index(s: &str, max: usize, line: usize, col: usize) -> R<usize> {
    if !positive(s) || decimal_cmp(s, &max.to_string()).is_gt() {
        return Err(err("E_POINTER", line, col));
    }
    s.parse().map_err(|_| err("E_POINTER", line, col))
}
#[derive(Clone)]
struct Pointer {
    key: Key,
    scope: Rc<str>,
    grain: u8,
    end_word: usize,
    end_slice: u16,
    units: usize,
    needs_boundaries: bool,
}
fn atom(
    s: &str,
    d: &Document,
    line: usize,
    col: usize,
    allow_unresolved_boundaries: bool,
) -> R<Pointer> {
    if let Some(&i) = d.section_indices.get(s) {
        let label = &d.sections[i].1;
        return Ok(Pointer {
            key: Key {
                label: label.clone(),
                word: 0,
                slice: 0,
                section: 0,
            },
            scope: s.into(),
            grain: 0,
            end_word: 0,
            end_slice: 0,
            units: 1,
            needs_boundaries: false,
        });
    }
    let a: Vec<_> = s.split('.').collect();
    if a.len() > 2 && (!positive(a[2]) || a.len() > 3) {
        return Err(err("E_POINTER", line, col));
    }
    let &i = d
        .line_indices
        .get(a[0])
        .ok_or_else(|| err("E_POINTER", line, col))?;
    let l = &d.lines[i];
    let mut p = Pointer {
        key: Key {
            label: l.key_label.clone(),
            word: 0,
            slice: 0,
            section: 1,
        },
        scope: l.scope.clone(),
        grain: 1,
        end_word: 0,
        end_slice: 0,
        units: 1,
        needs_boundaries: a.len() > 1 && l.needs_boundaries,
    };
    let scalar_limit =
        (allow_unresolved_boundaries && p.needs_boundaries).then(|| l.text.chars().count());
    if a.len() > 1 {
        // A newer segmentation may expose more words than the space-delimited
        // count, but each nonempty word still needs at least one scalar.
        let max = scalar_limit.map_or(l.word_count, |count| count.min(WORD_LIMIT));
        p.key.word = index(a[1], max, line, col)? as u16;
        p.end_word = p.key.word as usize;
        p.grain = 2;
        if p.needs_boundaries && !allow_unresolved_boundaries {
            return Err(err("E_BOUNDARIES", line, col));
        }
    }
    if a.len() > 2 {
        let count = scalar_limit
            .unwrap_or_else(|| d.slices.get(&(i, p.key.word as usize)).map_or(0, Vec::len));
        p.key.slice = index(a[2], count, line, col).map_err(|_| err("E_SLICE", line, col))? as u16;
        p.end_slice = p.key.slice;
        p.grain = 3;
    }
    Ok(p)
}
fn malformed_slice(s: &str) -> bool {
    s.split("..").any(|atom| {
        let parts: Vec<_> = atom.split('.').collect();
        parts.len() > 2 && (!positive(parts[2]) || parts.len() > 3)
    })
}
fn pointer(
    s: &str,
    d: &Document,
    line: usize,
    col: usize,
    allow_unresolved_boundaries: bool,
) -> R<Pointer> {
    if let Some((a, b)) = s.split_once("..") {
        let mut p = atom(a, d, line, col, allow_unresolved_boundaries)?;
        let q = atom(b, d, line, col, allow_unresolved_boundaries)?;
        if p.grain != q.grain || p.key >= q.key {
            return Err(err("E_SPAN", line, col));
        }
        // Only expression ordering needs extent; cross-line spans validate by endpoints.
        p.needs_boundaries |= q.needs_boundaries;
        if !p.needs_boundaries && p.scope == q.scope && p.grain >= 2 {
            p.units = if p.grain == 2 {
                usize::from(q.key.word - p.key.word) + 1
            } else if p.key.word == q.key.word {
                usize::from(q.key.slice - p.key.slice) + 1
            } else if let Some(prefix) = d.slice_prefix.get(&d.line_indices[p.scope.as_ref()]) {
                prefix[q.key.word as usize - 1] - prefix[p.key.word as usize - 1]
                    + usize::from(q.key.slice)
                    - usize::from(p.key.slice)
                    + 1
            } else {
                1
            };
        }
        p.end_word = q.key.word as usize;
        p.end_slice = q.key.slice;
        if p.scope != q.scope {
            p.scope = Rc::from("")
        }
        Ok(p)
    } else {
        atom(s, d, line, col, allow_unresolved_boundaries)
    }
}
fn expression_tokens(tokens: &[Token], line: usize, empty_col: usize, future: bool) -> R<bool> {
    let mut unknown = false;
    if tokens.is_empty() {
        return Err(err("E_EXPR_EMPTY", line, empty_col));
    }
    let mut rank = 0;
    let mut seen = BTreeSet::new();
    let mut profile = false;
    for t in tokens {
        let v = &t.value;
        let sig = v.chars().next().unwrap_or(' ');
        let r = match sig {
            '@' => 1,
            '+' => 2,
            '~' => 3,
            _ => return Err(err("E_SYNTAX", line, t.col)),
        };
        if sig == '@' && profile {
            return Err(err("E_EXPR_PROFILE", line, t.col));
        }
        if r < rank {
            return Err(err("E_EXPR_ORDER", line, t.col));
        }
        rank = r;
        profile |= sig == '@';
        let (name, param) = if let Some((a, b)) = v[1..].split_once('(') {
            if !b.ends_with(')') {
                return Err(err("E_EXPR_PARAMETER", line, t.col));
            }
            (a, Some(&b[..b.len() - 1]))
        } else {
            (&v[1..], None)
        };
        if !seen.insert((sig, name)) {
            return Err(err("E_EXPR_DUPLICATE", line, t.col));
        }
        let namespaced = name.starts_with("x-");
        if namespaced {
            let Some((ven, local)) = name[2..].split_once(':') else {
                return Err(err("E_NAMESPACE", line, t.col));
            };
            if !vendor(ven) || !identifier(local) {
                return Err(err("E_NAMESPACE", line, t.col));
            }
        } else if !identifier(name) {
            return Err(err("E_IDENTIFIER", line, t.col));
        }
        let bare = format!("{sig}{name}");
        if !namespaced
            && ((sig == '@' && !EXPRESSION_PROFILES.contains(&bare.as_str()))
                || (sig == '+' && !EXPRESSION_MODES.contains(&bare.as_str())))
        {
            if !future {
                return Err(err("E_UNKNOWN_TOKEN", line, t.col));
            }
            unknown = true;
        }
        if let Some(p) = param {
            if sig == '@' {
                return Err(err("E_EXPR_PROFILE", line, t.col));
            }
            if !namespaced && sig == '+' && EXPRESSION_MODES.contains(&bare.as_str()) && !number(p)
            {
                return Err(err("E_EXPR_PARAMETER", line, t.col));
            }
            if !number(p) && !identifier(p) {
                return Err(err("E_IDENTIFIER", line, t.col));
            }
        }
    }
    Ok(unknown)
}
fn utf8_fault(input: &[u8], error: std::str::Utf8Error) -> ParseError {
    let prefix = &input[..error.valid_up_to()];
    let line = prefix.iter().filter(|&&b| b == b'\n').count() + 1;
    let column = prefix
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(prefix.len() + 1, |last| prefix.len() - last);
    err("E_UTF8", line, column)
}

/// Parse bytes with a diagnostic at the first invalid UTF-8 byte.
pub fn parse_bytes(input: &[u8]) -> R<Document> {
    if input.starts_with(b"\xef\xbb\xbf") {
        return Err(err("E_BOM", 1, 1));
    }
    if input.len() > 1_048_576 {
        return Err(err("E_PAYLOAD_LIMIT", 1, 1));
    }
    match std::str::from_utf8(input) {
        Ok(text) => parse(text),
        Err(e) => {
            let prefix = &input[..e.valid_up_to()];
            let fault = utf8_fault(input, e);
            if fault.line == 1 {
                // Header diagnostics do not use row-token recovery.
                if let Err(e) = parse(std::str::from_utf8(prefix).unwrap()) {
                    if (e.line, e.column) != (1, 1) && e.column < fault.column {
                        return Err(e);
                    }
                }
                return Err(fault);
            }
            // A sentinel keeps the incomplete token out of semantic recovery.
            let mut text = std::str::from_utf8(prefix).unwrap().to_owned();
            text.push('\0');
            parse_inner(&text, Some(fault))
        }
    }
}

pub fn parse(input: &str) -> R<Document> {
    parse_inner(input, None)
}
fn parse_inner(input: &str, terminal_fault: Option<ParseError>) -> R<Document> {
    if input.starts_with('\u{feff}') {
        return Err(err("E_BOM", 1, 1));
    }
    if input.len() > 1_048_576 {
        return Err(err("E_PAYLOAD_LIMIT", 1, 1));
    }
    let mut rows = input.split_terminator('\n');
    let header = rows.next().unwrap_or("");
    if header.len() > PHYSICAL_LINE_LIMIT {
        return Err(err("E_PHYSICAL_LINE_LIMIT", 1, 1));
    }
    let header_cr = header.chars().position(|c| c == '\r');
    let header = header.split('\r').next().unwrap();
    let version = header
        .strip_prefix("lrsync v")
        .ok_or_else(|| err("E_HEADER", 1, 1))?;
    if !positive(version) {
        return Err(err("E_HEADER", 1, 8));
    }
    if let Some(column) = header_cr {
        return Err(err("E_LINE_ENDING", 1, column + 1));
    }
    let future = decimal_cmp(version, READER_VERSION).is_gt();
    // A declaration may follow the rows that depend on it. Only a complete,
    // preservable unknown statement can enable relaxed boundary validation.
    let allow_unresolved_boundaries = future
        && input
            .split_inclusive('\n')
            .skip(1)
            .enumerate()
            .any(|(offset, row)| {
                let Some(row) = row.strip_suffix('\n') else {
                    return false;
                };
                let keyword = row.split([' ', '#']).next().unwrap_or_default();
                identifier(keyword)
                    && !is_known_statement(keyword)
                    && row.len() <= PHYSICAL_LINE_LIMIT
                    && !row.chars().any(forbidden)
                    && lex(row, offset + 2).is_ok()
            });
    let mut unknown = false;
    let mut unresolved_voice_targets = false;
    let mut voice_data = voices::VoiceData::default();
    let mut d = Document {
        preserved: None,
        warnings: vec![],
        header: header.into(),
        meta: vec![],
        body: vec![],
        lines: vec![],
        sections: vec![],
        section_indices: HashMap::new(),
        line_indices: HashMap::new(),
        segments: vec![],
        tempos: BTreeMap::new(),
        slices: HashMap::new(),
        slice_prefix: HashMap::new(),
        voice_data: None,
    };
    let mut phase = 0;
    let empty_label: Rc<str> = Rc::from("");
    let mut last_slice = None;
    let mut last_timed_line = None;
    let mut meta = BTreeSet::new();
    let mut syncs = HashMap::new();
    let mut stages = BTreeSet::new();
    let mut exprs = BTreeSet::new();
    let mut rels = BTreeSet::new();
    let mut asserted = None;
    for (offset, row) in rows.enumerate() {
        let n = offset + 2;
        if row.len() > PHYSICAL_LINE_LIMIT {
            return Err(err("E_PHYSICAL_LINE_LIMIT", n, 1));
        }
        let mut pending = None;
        let mut t = Vec::new();
        let raw = match lex_into(row, n, &mut t) {
            Ok(raw) => raw,
            Err(e) => {
                pending = Some(
                    terminal_fault
                        .as_ref()
                        .filter(|p| p.line == n && e.column >= row.chars().count())
                        .cloned()
                        .unwrap_or(e),
                );
                String::new()
            }
        };
        if t.is_empty() {
            if let Some(e) = pending {
                return Err(e);
            }
            continue;
        }
        let v: Vec<&str> = t.iter().map(|t| t.value.as_str()).collect();
        let at = |i: usize, code| {
            if i >= t.len() {
                if let Some(e) = &pending {
                    return e.clone();
                }
            }
            err(code, n, t.get(i).map_or(row.chars().count() + 1, |t| t.col))
        };
        let require = |i: usize| -> R<&str> { v.get(i).copied().ok_or_else(|| at(i, "E_SYNTAX")) };
        let mut needs_boundaries = false;
        let segment_start = d.segments.len();
        let result = (|| -> R<()> {
            let label = is_lyric_keyword(v[0]);
            let untimed = label && t.get(1).is_some_and(|token| token.quoted);
            let known = is_known_statement(v[0]);
            if !known && !future {
                return Err(at(0, "E_UNKNOWN_STATEMENT"));
            }
            // The untimed line branch checks trailing fields after the lyric.
            for (i, token) in t.iter().enumerate() {
                if token.quoted
                    && !(future && !known && identifier(v[0]))
                    && !(v[0] == "tempo" && i > 0)
                    && !((v[0] == "meta" && i == 2)
                        || (v[0] == "section" && i == 2)
                        || (v[0] == "voice" && i == 3)
                        || (v[0] == "slices" && i >= 2)
                        || (label && i > 0 && (untimed || i <= 2))
                        || (v[0].starts_with("x-") && i == t.len() - 1))
                {
                    return Err(at(i, "E_SYNTAX"));
                }
            }
            match v[0] {
                "meta" => {
                    if phase > 0 {
                        return Err(at(0, "E_PHASE"));
                    }
                    let key = require(1)?;
                    if !identifier(key) {
                        return Err(at(1, "E_IDENTIFIER"));
                    }
                    if t.len() != 3 || !t[2].quoted {
                        return Err(at(2, "E_STRING"));
                    }
                    if key != "agent" && !meta.insert(key.to_owned()) {
                        return Err(at(1, "E_META_DUPLICATE"));
                    }
                    if key == "min-reader" {
                        if !d.meta.is_empty() {
                            return Err(at(0, "E_PHASE"));
                        }
                        let minimum = v[2];
                        if !positive(minimum)
                            || minimum == "1"
                            || decimal_cmp(minimum, version).is_gt()
                        {
                            return Err(at(2, "E_SYNTAX"));
                        }
                        if let Some(e) = &pending {
                            return Err(e.clone());
                        }
                        if decimal_cmp(minimum, READER_VERSION).is_gt() {
                            let mut error = at(2, "E_VERSION");
                            error.message = Some(
                                format!("the file needs a reader of version {minimum}").into(),
                            );
                            return Err(error);
                        }
                    }
                    if key == "words" {
                        if !unsigned(v[2]) {
                            return Err(at(2, "E_WORDS_ASSERTION"));
                        }
                        asserted = Some(v[2].to_owned())
                    }
                    d.meta.push((key.into(), v[2].into()));
                }
                "section" => {
                    if phase > 1 {
                        return Err(at(0, "E_PHASE"));
                    }
                    phase = 1;
                    if d.sections.last().is_some_and(|(_, l)| l.is_empty()) {
                        return Err(at(0, "E_SECTION"));
                    }
                    let id = require(1)?;
                    if !identifier(id) {
                        return Err(at(1, "E_IDENTIFIER"));
                    }
                    if d.section_indices.contains_key(id) {
                        return Err(at(1, "E_SECTION"));
                    }
                    if t.len() > 3 || (t.len() == 3 && !t[2].quoted) {
                        return Err(at(
                            2,
                            if v.get(2).is_some_and(|v| v.starts_with(['@', '+', '~'])) {
                                "E_BODY_TOKEN"
                            } else {
                                "E_SYNTAX"
                            },
                        ));
                    }
                    d.section_indices.insert(id.into(), d.sections.len());
                    d.sections.push((id.into(), Rc::from("")));
                    d.body.push(if t.len() == 3 {
                        format!("section {id} {}", quote(v[2]))
                    } else {
                        format!("section {id}")
                    });
                }
                label if is_lyric_keyword(label) => {
                    if phase > 1 {
                        return Err(at(0, "E_PHASE"));
                    }
                    phase = 1;
                    if d.sections.is_empty() {
                        return Err(at(0, "E_SECTION"));
                    }
                    if !positive(&label[1..])
                        || d.lines
                            .last()
                            .is_some_and(|l| decimal_cmp(&l.label[1..], &label[1..]).is_ge())
                    {
                        return Err(at(0, "E_LABEL"));
                    }
                    let timing = require(1)?;
                    let (timing_range, kept, text_index) = if untimed {
                        (None, false, 1)
                    } else {
                        if timing == "=" {
                            return Err(at(1, "E_SYNTAX"));
                        }
                        let kept = timing.starts_with('=');
                        let marker_len = usize::from(kept);
                        let bounds = range(&timing[marker_len..], n, t[1].col + marker_len)?;
                        if last_timed_line.is_some_and(|previous| previous > bounds) {
                            return Err(at(1, "E_LINE_ORDER"));
                        }
                        last_timed_line = Some(bounds);
                        require(2)?;
                        if !t[2].quoted {
                            return Err(at(2, "E_STRING"));
                        }
                        (Some(bounds), kept, 2)
                    };
                    let line_limit = d.lines.len() == 10_000;
                    if untimed && line_limit {
                        return Err(at(0, "E_LINE_LIMIT"));
                    }
                    let lyric = v[text_index];
                    if lyric.contains('\n') {
                        return Err(at(text_index, "E_LYRIC_NEWLINE"));
                    }
                    if !untimed {
                        if kept && v.get(3).is_some_and(|s| !s.starts_with(['@', '+', '~'])) {
                            return Err(at(3, "E_KEPT_CONFIDENCE"));
                        }
                        if t.len() > 4 {
                            return Err(at(4, "E_BODY_TOKEN"));
                        }
                        if t.len() == 4 && !number(v[3]) {
                            return Err(at(
                                3,
                                if v[3].starts_with(['@', '+', '~']) {
                                    "E_BODY_TOKEN"
                                } else {
                                    "E_NUMBER"
                                },
                            ));
                        }
                    }
                    if line_limit {
                        return Err(at(0, "E_LINE_LIMIT"));
                    }
                    let word_count = word_spans(lyric).count();
                    if word_count > WORD_LIMIT {
                        return Err(at(text_index, "E_WORD_LIMIT"));
                    }
                    if untimed && t.len() > 2 {
                        return Err(at(
                            2,
                            if !t[2].quoted && v[2].starts_with(['@', '+', '~']) {
                                "E_BODY_TOKEN"
                            } else {
                                "E_SYNTAX"
                            },
                        ));
                    }
                    if let Some((_, first)) = d.sections.last_mut() {
                        if first.is_empty() {
                            *first = label[1..].into()
                        }
                    }
                    d.line_indices.insert(label.into(), d.lines.len());
                    let line = Line {
                        label: label.into(),
                        key_label: Rc::from(&label[1..]),
                        scope: Rc::from(label),
                        section_index: d.sections.len() - 1,
                        timing_range,
                        kept,
                        confidence: v.get(3).map(|&value| value.into()),
                        text: lyric.into(),
                        word_count,
                        needs_boundaries: boundaries(lyric),
                    };
                    d.body.push(if line.range().is_some() {
                        line.canonical_row(
                            &timing[usize::from(kept)..],
                            kept,
                            line.confidence.as_deref(),
                        )
                    } else {
                        untimed_row(label, lyric)
                    });
                    d.lines.push(line);
                }
                "slices" => {
                    if phase > 2 {
                        return Err(at(0, "E_PHASE"));
                    }
                    phase = 2;
                    let p = atom(require(1)?, &d, n, t[1].col, allow_unresolved_boundaries)?;
                    if p.grain != 2 {
                        return Err(at(1, "E_SLICE"));
                    }
                    let li = d.line_indices[p.scope.as_ref()];
                    let key = (li, p.key.word as usize);
                    if last_slice.is_some_and(|prev| prev >= key) {
                        return Err(at(1, "E_SLICE"));
                    }
                    let mut joined = String::new();
                    let mut ends = Vec::new();
                    let mut count = 0;
                    for i in 2..t.len() {
                        if !t[i].quoted || v[i].is_empty() {
                            return Err(at(i, "E_SLICE"));
                        }
                        joined.push_str(v[i]);
                        count += v[i].chars().count();
                        ends.push(count);
                    }
                    // Completed fields retain their input-position priority. A partial
                    // lexed row cannot establish a count or concatenation failure.
                    if let Some(e) = &pending {
                        return Err(e.clone());
                    }
                    if t.len() < 4 {
                        return Err(at(2, "E_SLICE"));
                    }
                    last_slice = Some(key);
                    if p.needs_boundaries {
                        needs_boundaries = true;
                        return Ok(());
                    }
                    let (word, _, _) = word_spans(&d.lines[li].text)
                        .nth(p.key.word as usize - 1)
                        .unwrap();
                    if joined != word {
                        return Err(at(1, "E_SLICE"));
                    }
                    d.slices.insert(key, ends);
                    d.body.push(format!(
                        "slices {} {}",
                        v[1],
                        v[2..]
                            .iter()
                            .map(|s| quote(s))
                            .collect::<Vec<_>>()
                            .join(" ")
                    ));
                }
                "tempo" => {
                    phase = 3;
                    let field = |i: usize| -> R<&str> {
                        if t.get(i).is_some_and(|token| !token.quoted) {
                            Ok(v[i])
                        } else {
                            Err(at(i, "E_TEMPO"))
                        }
                    };
                    let anchor = ms(field(1)?, n, t[1].col)?;
                    if d.tempos.contains_key(&anchor) {
                        return Err(at(1, "E_TEMPO_DUPLICATE"));
                    }
                    let milli_bpm = milli_bpm(field(2)?).ok_or_else(|| at(2, "E_TEMPO_BPM"))?;
                    let (beats, unit) = meter(field(3)?).ok_or_else(|| at(3, "E_TEMPO_METER"))?;
                    if t.len() > 4 {
                        return Err(at(4, "E_TEMPO"));
                    }
                    d.tempos.insert(
                        anchor,
                        Tempo {
                            milli_bpm,
                            beats,
                            unit,
                            line: n,
                            meter_column: t[3].col,
                            row: v.join(" ").into(),
                        },
                    );
                }
                "sync" => {
                    phase = 3;
                    let p = atom(require(1)?, &d, n, t[1].col, allow_unresolved_boundaries)?;
                    if p.grain != 1 {
                        return Err(at(1, "E_POINTER"));
                    }
                    let l = &d.lines[d.line_indices[v[1]]];
                    let (line_start, line_end) =
                        l.range().ok_or_else(|| at(1, "E_SYNC_OUTSIDE"))?;
                    if syncs.insert(v[1].to_owned(), n).is_some() {
                        return Err(at(1, "E_SYNC_DUPLICATE"));
                    }
                    if t.len() < 3 {
                        return Err(at(2, "E_SYNC_TARGET"));
                    }
                    if l.needs_boundaries && !allow_unresolved_boundaries {
                        return Err(at(2, "E_BOUNDARIES"));
                    }
                    let mut prev = (0, 0);
                    for i in 2..t.len() {
                        let (target, kept, time) =
                            binding_parts(v[i]).ok_or_else(|| at(i, "E_SYNC_TARGET"))?;
                        let q = atom(
                            &format!("{}.{}", v[1], target),
                            &d,
                            n,
                            t[i].col,
                            allow_unresolved_boundaries,
                        )?;
                        needs_boundaries |= q.needs_boundaries;
                        let idx = (q.key.word, q.key.slice);
                        if idx.0 == prev.0 && (idx.1 == 0 || prev.1 == 0) && idx != prev {
                            return Err(at(i, "E_SYNC_GRAIN"));
                        }
                        if idx <= prev {
                            return Err(at(i, "E_SYNC_TARGET"));
                        }
                        prev = idx;
                        let time = if let Some((time, c)) = time.split_once('(') {
                            if kept {
                                return Err(at(i, "E_KEPT_CONFIDENCE"));
                            }
                            if !c.ends_with(')') || !number(&c[..c.len() - 1]) {
                                return Err(at(i, "E_NUMBER"));
                            }
                            time
                        } else {
                            time
                        };
                        let (a, b) = range(time, n, t[i].col + target.len() + 1)?;
                        if a < line_start || b > line_end {
                            return Err(at(i, "E_SYNC_OUTSIDE"));
                        }
                    }
                    d.push_segment(Segment {
                        rank: 0,
                        key: p.key,
                        units: 0,
                        row: v.join(" ").into(),
                    });
                }
                "expr" => {
                    if d.slice_prefix.is_empty() {
                        for &(li, _) in d.slices.keys() {
                            d.slice_prefix.entry(li).or_insert_with(|| {
                                let mut prefix = vec![0];
                                for w in 1..=d.lines[li].word_count {
                                    prefix.push(
                                        prefix.last().unwrap()
                                            + d.slices.get(&(li, w)).map_or(1, Vec::len),
                                    );
                                }
                                prefix
                            });
                        }
                    }
                    phase = 3;
                    if t.len() < 2 {
                        return Err(at(1, "E_EXPR_EMPTY"));
                    }
                    let mut i = 1;
                    let mut scope = None;
                    while i < t.len() {
                        if v[i].starts_with(['@', '+', '~']) {
                            return Err(at(i, "E_EXPR_EMPTY"));
                        }
                        let p = pointer(v[i], &d, n, t[i].col, allow_unresolved_boundaries)?;
                        needs_boundaries |= p.needs_boundaries;
                        if p.scope.is_empty() || p.grain == 1 && v[i].contains("..") {
                            return Err(at(i, "E_EXPR_TARGET"));
                        }
                        if scope.as_ref().is_some_and(|s| s != &p.scope) {
                            return Err(at(i, "E_EXPR_TARGET"));
                        }
                        scope = Some(p.scope.clone());
                        // Resolved, same-scope pointers have a unique integer identity.
                        // Keep both endpoints so words, slices and spans stay distinct.
                        let owner = if p.grain == 0 {
                            d.section_indices[v[i]]
                        } else {
                            d.line_indices[p.scope.as_ref()]
                        };
                        if !exprs.insert((
                            owner,
                            p.grain,
                            p.key.word,
                            p.key.slice,
                            p.end_word as u16,
                            p.end_slice,
                        )) {
                            return Err(at(i, "E_EXPR_TARGET"));
                        }
                        let begin = i;
                        i += 1;
                        while i < t.len() && v[i].starts_with(['@', '+', '~']) {
                            i += 1
                        }
                        if begin + 1 == i && i == t.len() {
                            if let Some(e) = &pending {
                                return Err(e.clone());
                            }
                        }
                        unknown |= expression_tokens(
                            &t[begin + 1..i],
                            n,
                            t[begin].col + v[begin].chars().count(),
                            future,
                        )?;
                        if p.grain == 0 && v[begin + 1..i].iter().any(|t| t.starts_with('~')) {
                            voice_data.record_group("section", v[begin], n, t[begin].col);
                        }
                        d.push_segment(Segment {
                            rank: 1,
                            key: p.key,
                            units: p.units as u32,
                            row: v[begin..i].join(" ").into(),
                        });
                    }
                }
                "rel" => {
                    phase = 3;
                    if !matches!(require(1)?, "rhyme" | "call-response") {
                        if !future || !identifier(v[1]) {
                            return Err(at(1, "E_UNKNOWN_TOKEN"));
                        }
                        unknown = true;
                    }
                    if !identifier(require(2)?) {
                        return Err(at(2, "E_IDENTIFIER"));
                    }
                    if !rels.insert(v[2].to_owned()) {
                        return Err(at(2, "E_REL_ID"));
                    }
                    let mut seen = BTreeSet::new();
                    let mut first = None;
                    for i in 3..t.len() {
                        if i == 259 {
                            return Err(at(i, "E_REL_LIMIT"));
                        }
                        if !seen.insert(v[i]) {
                            return Err(at(i, "E_REL_TARGETS"));
                        }
                        let p = pointer(v[i], &d, n, t[i].col, allow_unresolved_boundaries)
                            .map_err(|e| {
                                if e.code == "E_POINTER" && !malformed_slice(v[i]) {
                                    at(i, "E_REL_TARGETS")
                                } else {
                                    e
                                }
                            })?;
                        needs_boundaries |= p.needs_boundaries;
                        if first.is_none() {
                            first = Some(p.key)
                        }
                    }
                    if t.len() < 5 {
                        if let Some(e) = &pending {
                            return Err(e.clone());
                        }
                        return Err(at(3, "E_REL_TARGETS"));
                    }
                    d.push_segment(Segment {
                        rank: 2,
                        key: first.unwrap(),
                        units: 0,
                        row: v.join(" ").into(),
                    });
                }
                "voice" | "group-order" => {
                    phase = 3;
                    let (segment, unresolved) = voice_data.parse_row(
                        &d,
                        &t,
                        n,
                        &at,
                        &empty_label,
                        allow_unresolved_boundaries,
                    )?;
                    needs_boundaries = unresolved;
                    unresolved_voice_targets |= unresolved;
                    d.push_segment(segment);
                }
                "stage" => {
                    phase = 3;
                    let id = require(1)?;
                    if !identifier(id) {
                        return Err(at(1, "E_IDENTIFIER"));
                    }
                    if !stages.insert(id.to_owned()) {
                        return Err(at(1, "E_STAGE_ID"));
                    }
                    let mut i = 2;
                    let mut first = None;
                    while i < t.len() && !v[i].starts_with('~') {
                        let p = pointer(v[i], &d, n, t[i].col, allow_unresolved_boundaries)?;
                        needs_boundaries |= p.needs_boundaries;
                        if first.is_none() {
                            first = Some(p.key);
                        }
                        i += 1;
                    }
                    let Some(key) = first else {
                        return Err(at(2, "E_STAGE"));
                    };
                    for j in i..t.len() {
                        if !v[j].starts_with('~') {
                            return Err(at(j, "E_STAGE"));
                        }
                        expression_tokens(&t[j..j + 1], n, t[j].col, false)?;
                    }
                    if i < t.len() {
                        voice_data.record_group("stage", id, n, t[1].col);
                    }
                    d.push_segment(Segment {
                        rank: 4,
                        key,
                        units: 0,
                        row: v.join(" ").into(),
                    });
                }
                name if name.starts_with("x-") => {
                    phase = 3;
                    if !vendor(&name[2..]) {
                        return Err(at(0, "E_NAMESPACE"));
                    }
                    if !(t.len() == 2 || t.len() == 3) || !t.last().unwrap().quoted {
                        if let Some(e) = &pending {
                            return Err(e.clone());
                        }
                        return Err(at(1, "E_NAMESPACE"));
                    }
                    let key = if t.len() == 3 {
                        let p = pointer(v[1], &d, n, t[1].col, allow_unresolved_boundaries)
                            .map_err(|e| {
                                if e.code == "E_SLICE" || malformed_slice(v[1]) {
                                    e
                                } else {
                                    at(1, "E_EXTENSION_POINTER")
                                }
                            })?;
                        needs_boundaries = p.needs_boundaries;
                        p.key
                    } else {
                        Key {
                            label: empty_label.clone(),
                            word: 0,
                            slice: 0,
                            section: 0,
                        }
                    };
                    d.push_segment(Segment {
                        rank: 6,
                        key,
                        units: 0,
                        row: raw.into(),
                    });
                }
                name if future && identifier(name) => {
                    if let Some(e) = &pending {
                        return Err(e.clone());
                    }
                    for (i, c) in row.chars().enumerate() {
                        if forbidden(c) {
                            return Err(err("E_CONTROL", n, i + 1));
                        }
                    }
                    unknown = true;
                }
                _ => return Err(at(0, "E_UNKNOWN_STATEMENT")),
            }
            Ok(())
        })();
        match (result, pending) {
            (Err(e), Some(p)) if p.column < e.column => return Err(p),
            (Err(e), _) => return Err(e),
            (_, Some(p)) => return Err(p),
            _ => (),
        }
        if needs_boundaries {
            // Preserve the entire row and expose none of its provisional semantics.
            d.segments.truncate(segment_start);
            unknown = true;
        }
    }
    if !input.ends_with('\n') {
        return Err(err(
            "E_FINAL_LF",
            input.bytes().filter(|&b| b == b'\n').count() + 1,
            input.rsplit('\n').next().unwrap().chars().count() + 1,
        ));
    }
    if d.sections.is_empty() || d.sections.last().is_some_and(|(_, l)| l.is_empty()) {
        return Err(err("E_SECTION", 1, 1));
    }
    let total = d
        .lines
        .iter()
        .try_fold(0usize, |n, l| n.checked_add(l.word_count))
        .ok_or_else(|| err("E_WORDS_ASSERTION", 1, 1))?
        .to_string();
    if asserted.is_some_and(|a| a != total) {
        if !allow_unresolved_boundaries || !d.lines.iter().any(|line| line.needs_boundaries) {
            return Err(err("E_WORDS_ASSERTION", 1, 1));
        }
        unknown = true;
    }
    if !unknown && !meta.contains("words") {
        d.meta.push(("words".into(), total));
    }
    drop((meta, stages, exprs, rels));
    d.warnings = sync_warnings(&d, &syncs);
    drop(syncs);
    if voice_data.uses_portable_groups(&d) {
        d.warnings.extend(voices::validate(
            &d,
            &voice_data,
            !unresolved_voice_targets,
        )?);
        d.warnings.sort_by_key(|w| (w.line, w.column));
        if !unresolved_voice_targets {
            d.voice_data = Some(Box::new(voice_data));
        }
    }
    if unknown {
        d.preserved = Some(input.into());
        // Keep concrete source diagnostics first, including for strict validation.
        d.warnings.push(err("W_FORWARD_CONTENT", 1, 1));
    }
    let canonical = canonicalize(&d);
    if canonical.len() > 1_048_576 {
        return Err(err("E_PAYLOAD_LIMIT", 1, 1));
    }
    for row in canonical.lines() {
        if row.len() > PHYSICAL_LINE_LIMIT {
            let source = if row.starts_with("expr ") {
                let scope = row.split(' ').nth(1).unwrap().split('.').next().unwrap();
                input
                    .lines()
                    .position(|r| {
                        r.starts_with("expr ")
                            && r.split(' ')
                                .nth(1)
                                .is_some_and(|p| p.split('.').next() == Some(scope))
                    })
                    .unwrap_or(0)
                    + 1
            } else {
                1
            };
            return Err(err("E_PHYSICAL_LINE_LIMIT", source, 1));
        }
    }
    Ok(d)
}
struct SyncBinding<'a> {
    line_index: usize,
    target: &'a str,
    word: usize,
    slice: usize,
    start: u32,
    end: u32,
    kept: bool,
    confidence: Option<&'a str>,
    parallel: bool,
    column: usize,
}

// Expressions may follow sync rows, so layer checks run after all syntax and
// hard invariants pass. Ranges use word/slice coordinates; whole words cover
// all their declared slices, and section/line expressions cover every unit.
fn visit_sync_bindings<'a>(d: &'a Document, mut visit: impl FnMut(SyncBinding<'a>)) {
    type Range = ((u16, u16), (u16, u16));
    let mut sections = BTreeSet::new();
    let mut ranges: HashMap<Rc<str>, Vec<Range>> = HashMap::new();
    for s in d.segments.iter().filter(|s| s.rank == 1) {
        let fields: Vec<_> = s.row.split(' ').collect();
        if !fields[1..]
            .iter()
            .any(|token| matches!(token.split('(').next(), Some("+adlib" | "+backing")))
        {
            continue;
        }
        let p = pointer(fields[0], d, 1, 1, false).expect("validated expression");
        if p.grain == 0 {
            sections.insert(p.scope);
            continue;
        }
        let start = (p.key.word, p.key.slice);
        let end = if p.grain == 1 {
            (u16::MAX, u16::MAX)
        } else {
            let q = atom(fields[0].split("..").last().unwrap(), d, 1, 1, false)
                .expect("validated endpoint");
            (
                q.key.word,
                if p.grain == 2 { u16::MAX } else { q.key.slice },
            )
        };
        ranges.entry(p.scope).or_default().push((start, end));
    }
    for s in d.segments.iter().filter(|s| s.rank == 0) {
        // A validated sync row contains only bare ASCII fields.
        let mut fields = s.row.split(' ');
        let line_index = d.line_indices[fields.nth(1).unwrap()];
        let l = &d.lines[line_index];
        let mut column = "sync ".len() + l.label.len() + 2;
        for field in fields {
            let (target, kept, timing) = binding_parts(field).unwrap();
            let p = atom(&format!("{}.{}", l.label, target), d, 1, 1, false)
                .expect("validated binding");
            let word = p.key.word;
            let (start, end) = if p.grain == 3 {
                ((word, p.key.slice), (word, p.key.slice))
            } else {
                let count = d
                    .slices
                    .get(&(line_index, word as usize))
                    .map_or(u16::MAX, |s| s.len() as u16);
                ((word, 1), (word, count))
            };
            let parallel = sections.contains(d.sections[l.section_index].0.as_str())
                || ranges
                    .get(&l.scope)
                    .is_some_and(|rs| rs.iter().any(|&(a, b)| a <= start && end <= b));
            let (time, confidence) = binding_time(timing);
            let (start, end) = range(time, 1, 1).unwrap();
            visit(SyncBinding {
                line_index,
                target,
                word: word as usize,
                slice: p.key.slice as usize,
                start,
                end,
                kept,
                confidence,
                parallel,
                column,
            });
            column += field.len() + 1;
        }
    }
}
fn sync_warnings(d: &Document, sources: &HashMap<String, usize>) -> Vec<ParseError> {
    let mut warnings = Vec::new();
    let mut last_row = 0;
    let mut ends = [0; 2];
    visit_sync_bindings(d, |binding| {
        let line = &d.lines[binding.line_index];
        let row = sources[&line.label];
        if row != last_row {
            ends = [line.range().expect("validated sync line").0; 2];
            last_row = row;
        }
        let layer = usize::from(binding.parallel);
        if binding.start < ends[layer] {
            warnings.push(err("E_SYNC_OVERLAP", row, binding.column));
        }
        ends[layer] = ends[layer].max(binding.end);
    });
    warnings.sort_by_key(|w| (w.line, w.column));
    warnings
}
impl Document {
    fn push_segment(&mut self, segment: Segment) {
        // Fixed-size growth bounds both spare capacity and the temporary old/new
        // allocation overlap counted by the heap budget near power-of-two cliffs.
        if self.segments.len() == self.segments.capacity() {
            self.segments.reserve_exact(1024);
        }
        self.segments.push(segment);
    }
    /// Non-fatal source diagnostics in source order, then the document-wide
    /// forward warning, if any. An edit appends its drops last, in input order;
    /// an edit never carries the forward warning, since it refuses forward content.
    pub fn warnings(&self) -> &[ParseError] {
        &self.warnings
    }
    /// Reject warnings without changing ordinary parsing or round-trip behavior.
    pub fn check_strict(&self) -> R<()> {
        self.warnings.first().cloned().map_or(Ok(()), Err)
    }
    pub fn has_forward_content(&self) -> bool {
        self.preserved.is_some()
    }
}
pub fn canonicalize(d: &Document) -> String {
    if let Some(raw) = &d.preserved {
        return raw.clone();
    }
    let mut out = format!("{}\n", d.header);
    for (k, v) in &d.meta {
        out.push_str(&format!("meta {k} {}\n", quote(v)))
    }
    for row in &d.body {
        out.push_str(row);
        out.push('\n')
    }
    for tempo in d.tempos.values() {
        out.push_str(&tempo.row);
        out.push('\n');
    }
    let segments = ordered_segments(d);
    let mut prev_scope = None;
    for s in segments {
        if s.rank == 1 {
            if prev_scope == Some((&s.key.label, s.key.section)) {
                out.pop();
                out.push(' ')
            } else {
                out.push_str("expr ")
            }
            prev_scope = Some((&s.key.label, s.key.section))
        } else {
            prev_scope = None
        }
        out.push_str(&s.row);
        out.push('\n')
    }
    out
}
fn ordered_segments(d: &Document) -> Vec<&Segment> {
    let mut segments: Vec<_> = d.segments.iter().collect();
    segments.sort_by(|a, b| {
        a.rank
            .cmp(&b.rank)
            .then_with(|| match (a.key.label.is_empty(), b.key.label.is_empty()) {
                (true, false) => std::cmp::Ordering::Greater,
                (false, true) => std::cmp::Ordering::Less,
                _ if a.rank == 1 => {
                    decimal_cmp(&a.key.label, &b.key.label).then(a.key.section.cmp(&b.key.section))
                }
                _ => a.key.cmp(&b.key),
            })
            .then_with(|| {
                if a.rank == 1 {
                    a.expression_order().cmp(&b.expression_order())
                } else if a.rank == 2 {
                    a.row
                        .split_whitespace()
                        .nth(2)
                        .cmp(&b.row.split_whitespace().nth(2))
                } else if a.rank == 4 {
                    a.row.split(' ').nth(1).cmp(&b.row.split(' ').nth(1))
                } else {
                    std::cmp::Ordering::Equal
                }
            })
    });
    segments
}
pub fn validate(s: &str) -> R<()> {
    parse(s).map(|_| ())
}
pub fn validate_tier(s: &str, _tier: Tier) -> R<()> {
    validate(s)
}
mod cadence;
pub use cadence::{cadence, cadence_json, CadenceRow, Layer, DEFAULT_DIVISION};
mod edit;
pub use edit::edit;
mod json;
pub use json::{from_json_projection, to_json_projection, JsonProjectionError};
mod lyrics;
pub use lyrics::{from_lyrics, from_lyrics_bytes};
mod retime;
pub use retime::{retime, retime_many, RetimeChange, RetimeOptions};
mod voices;
mod words;
pub use words::words;
#[cfg(target_arch = "wasm32")]
mod browser;
include!("corpus.rs");
pub fn fixture_corpus_report() -> Result<String, String> {
    let mut out = String::from("lrsync corpus report v1\n");
    for &(class, path, input, expected) in CORPUS {
        out.push_str(&format!("{class}\t{path}\t"));
        if class == "json-malformed" {
            let source = std::str::from_utf8(input).map_err(|e| e.to_string())?;
            let e = from_json_projection(source)
                .err()
                .ok_or_else(|| format!("{path} accepted"))?;
            if e.0.code != expected.trim() {
                return Err(format!("{path}: expected {expected}, got {e}"));
            }
            out.push_str(&format!("{e}\n"));
        } else if class == "malformed" {
            let e = parse_bytes(input)
                .and_then(|d| d.check_strict())
                .err()
                .ok_or_else(|| format!("{path} accepted"))?;
            if e.to_string() != expected.trim() {
                return Err(format!("{path}: expected {expected}, got {e}"));
            }
            out.push_str("rejected\n")
        } else {
            let input = std::str::from_utf8(input).map_err(|e| e.to_string())?;
            let d = if matches!(class, "json-import" | "json-warning") {
                from_json_projection(input).map_err(|e| e.to_string())?
            } else {
                parse(input).map_err(|e| format!("{path}: {e}"))?
            };
            if matches!(class, "warning" | "json-warning") {
                let e = d
                    .check_strict()
                    .err()
                    .ok_or_else(|| format!("{path}: missing warning"))?;
                let actual = if class == "json-warning" {
                    e.code.to_owned()
                } else {
                    e.to_string()
                };
                if actual != expected.trim() {
                    return Err(format!("{path}: expected {expected}, got {actual}"));
                }
                out.push_str(&format!("warning: {e}\t"));
            }
            let c = canonicalize(&d);
            if matches!(class, "canonical" | "preservation" | "forward") && c != input {
                return Err(format!("{path}: canonical/preserved bytes changed"));
            }
            if class == "normalization" && path.contains(".input.") {
                let expected_path = path.replace(".input.", ".expected.");
                let expected = CORPUS
                    .iter()
                    .find(|(_, p, _, _)| *p == expected_path)
                    .ok_or_else(|| format!("{path}: missing expected fixture"))?
                    .2;
                if c.as_bytes() != expected {
                    return Err(format!("{path}: normalization differs"));
                }
            }
            let json = to_json_projection(&d).map_err(|e| e.to_string())?;
            let imported = from_json_projection(&json).map_err(|e| format!("{path}: {e}"))?;
            if canonicalize(&imported) != c
                || to_json_projection(&imported).map_err(|e| e.to_string())? != json
            {
                return Err(format!("{path}: JSON closure failed"));
            }
            for b in c.bytes().chain(json.bytes()) {
                out.push_str(&format!("{b:02x}"))
            }
            for &(_, division, expected) in CADENCE_CASES.iter().filter(|case| case.0 == path) {
                let result = cadence(&d, division);
                let (actual, report) = match &result {
                    Ok(Some(rows)) => (
                        rows.iter()
                            .map(CadenceRow::to_string)
                            .collect::<Vec<_>>()
                            .join("\n"),
                        cadence_json(Some(rows)),
                    ),
                    Ok(None) => ("No tempo map.".into(), cadence_json(None)),
                    Err(e) => (e.to_string(), e.to_string()),
                };
                let imported_result = cadence(&imported, division);
                if actual != expected
                    || imported_result.as_ref().map_err(|e| e.code)
                        != result.as_ref().map_err(|e| e.code)
                {
                    return Err(format!("{path}: cadence division {division}, expected {expected:?}, got {actual:?}"));
                }
                out.push_str(&format!("\tcadence({division})={report}"));
            }
            if class == "canonical" {
                out.push_str("\twords=");
                out.push_str(words(&d).trim_end_matches('\n'));
            }
            out.push('\n')
        }
    }
    Ok(out)
}
#[cfg(all(target_arch = "wasm32", not(feature = "parser-only")))]
fn wasm_corpus_report_bytes() -> &'static [u8] {
    static REPORT: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    REPORT.get_or_init(|| {
        fixture_corpus_report()
            .expect("valid embedded corpus")
            .into_bytes()
    })
}
#[cfg(all(target_arch = "wasm32", not(feature = "parser-only")))]
#[no_mangle]
pub extern "C" fn lrsync_corpus_report_len() -> usize {
    wasm_corpus_report_bytes().len()
}
#[cfg(all(target_arch = "wasm32", not(feature = "parser-only")))]
#[no_mangle]
pub extern "C" fn lrsync_corpus_report_byte(index: usize) -> u8 {
    wasm_corpus_report_bytes().get(index).copied().unwrap_or(0)
}

#[cfg(test)]
mod comment_whitespace_tests {
    use super::*;

    #[test]
    fn accepts_empty_and_interior_spaces() {
        assert!(lex("#", 1).is_ok());
        assert!(lex("# a  b", 1).is_ok());
    }

    #[test]
    fn rejects_trailing_whitespace_after_forbidden_scalars() {
        for row in [
            "# c ",
            "# c\u{00a0}",
            "# c\u{3000}",
            "# c\u{2003}",
            "#  ",
            "zap x # c ",
        ] {
            assert_eq!(
                lex(row, 1).unwrap_err().to_string(),
                format!("E_WHITESPACE at 1:{}", row.chars().count())
            );
        }
        assert_eq!(lex("# c\t", 1).unwrap_err().to_string(), "E_CONTROL at 1:4");
    }
}
