use super::{
    atom, binding_parts, binding_time, decimal_cmp, err, lex, number, parse, parse_bytes, range,
    Document, R,
};
use std::{cmp::Ordering, collections::HashMap, ops::Range};

#[derive(Default, Clone, Copy)]
pub struct RetimeOptions<'a> {
    /// None preserves the current state. Some(false) writes a proposal.
    pub kept: Option<bool>,
    pub confidence: Option<&'a str>,
    pub grow_line: bool,
}

#[derive(Clone, Copy)]
pub struct RetimeChange<'a> {
    pub pointer: &'a str,
    pub timing: &'a str,
    pub options: RetimeOptions<'a>,
}

struct LineEdit {
    range: Option<(u32, u32)>,
    timing: Option<String>,
    kept: bool,
    confidence: Option<String>,
    dirty: bool,
}

struct SyncEdit {
    existing: Option<(usize, usize)>,
    bindings: Vec<((u16, u16), String)>,
}

struct Patch<'a> {
    range: Range<usize>,
    is_replace: bool,
    insert_label: &'a str,
    text: String,
}

/// Return the edited source text and its validated document.
/// Request errors are at 1:1. DSL errors and warnings use the source layout.
pub fn retime(
    input: &[u8],
    pointer: &str,
    timing: &str,
    options: RetimeOptions<'_>,
) -> R<(String, Document)> {
    retime_many(
        input,
        &[RetimeChange {
            pointer,
            timing,
            options,
        }],
    )
}

/// Apply a sequence of retime changes in one parse and validate the resulting document once.
/// All changes take effect or none do. Request errors are at 1:1; DSL errors and warnings use
/// the edited document's source layout.
pub fn retime_many(input: &[u8], changes: &[RetimeChange<'_>]) -> R<(String, Document)> {
    let document = parse_bytes(input)?;
    if document.has_forward_content() {
        return Err(err("E_FORWARD_EDIT", 1, 1));
    }
    let source = std::str::from_utf8(input).expect("validated DSL");
    if changes.is_empty() {
        return Ok((source.to_owned(), document));
    }

    let mut validated = Vec::with_capacity(changes.len());
    for change in changes {
        if change.pointer.contains("..") {
            return Err(err("E_POINTER", 1, 1));
        }
        let target = atom(change.pointer, &document, 1, 1, false)?;
        if target.grain == 0 {
            return Err(err("E_POINTER", 1, 1));
        }
        let (start, end) = range(change.timing, 1, 1).map_err(|error| err(error.code, 1, 1))?;
        if change.options.kept == Some(true) && change.options.confidence.is_some() {
            return Err(err("E_KEPT_CONFIDENCE", 1, 1));
        }
        if change.options.confidence.is_some_and(|value| !number(value)) {
            return Err(err("E_NUMBER", 1, 1));
        }
        if (change.options.confidence.is_some() && change.options.kept.is_none())
            || (change.options.grow_line && target.grain == 1)
        {
            return Err(err("E_RETIME_OPTIONS", 1, 1));
        }
        let line_idx = document.line_indices[target.scope.as_ref()];
        validated.push((line_idx, target, start, end, change));
    }

    let mut line_spans: Vec<Option<Range<usize>>> = vec![None; document.lines.len()];
    let mut sync_spans: Vec<Option<Range<usize>>> = vec![None; document.lines.len()];
    let mut existing_syncs: Vec<(&str, usize)> = Vec::new();
    let mut default_sync_insert = None;

    let mut offset = 0;
    for raw_row in source.split_inclusive('\n') {
        let row_end = offset + raw_row.len();
        let row = raw_row.strip_suffix('\n').unwrap_or(raw_row);
        let keyword = row.split([' ', '#']).next().unwrap_or("");
        if let Some(&idx) = document.line_indices.get(keyword) {
            if row.as_bytes().get(keyword.len()) == Some(&b' ') {
                line_spans[idx] = Some(offset..offset + row.len());
            }
        } else if let Some(sync) = row.strip_prefix("sync ") {
            let label = sync.split_once(' ').unwrap().0;
            let idx = document.line_indices[label];
            sync_spans[idx] = Some(offset..offset + row.len());
            existing_syncs.push((label, offset));
        } else if matches!(
            keyword,
            "expr" | "rel" | "voice" | "stage" | "group-order"
        ) || keyword.starts_with("x-")
        {
            default_sync_insert.get_or_insert(offset);
        }
        offset = row_end;
    }

    let mut line_edits: HashMap<usize, LineEdit> = HashMap::new();
    let mut sync_edits: HashMap<usize, SyncEdit> = HashMap::new();

    for (line_idx, target, start, end, change) in validated {
        let line = &document.lines[line_idx];
        if target.grain == 1 {
            let entry = line_edits.entry(line_idx).or_insert_with(|| LineEdit {
                range: line.range(),
                timing: None,
                kept: line.kept,
                confidence: line.confidence.as_deref().map(str::to_owned),
                dirty: false,
            });
            entry.range = Some((start, end));
            entry.timing = Some(change.timing.to_owned());
            if let Some(kept) = change.options.kept {
                entry.kept = kept;
                entry.confidence = change.options.confidence.map(str::to_owned);
            }
            entry.dirty = true;
        } else {
            let index = (target.key.word, target.key.slice);
            let word_or_slice = &change.pointer[line.label.len() + 1..];
            let sync = sync_edits.entry(line_idx).or_insert_with(|| {
                if let Some(row) = &sync_spans[line_idx] {
                    let (_, raw) = lex(&source[row.clone()], 1).expect("validated sync row");
                    let bindings = raw
                        .split(' ')
                        .skip(2)
                        .map(|field| (binding_index(field), field.to_owned()))
                        .collect();
                    SyncEdit {
                        existing: Some((row.start, raw.len())),
                        bindings,
                    }
                } else {
                    SyncEdit {
                        existing: None,
                        bindings: Vec::new(),
                    }
                }
            });
            match sync
                .bindings
                .binary_search_by_key(&index, |(key, _)| *key)
            {
                Ok(slot) => {
                    let (_, kept, time) = binding_parts(&sync.bindings[slot].1).unwrap();
                    let current = Some((kept, binding_time(time).1));
                    sync.bindings[slot].1 =
                        binding(word_or_slice, change.timing, &change.options, current);
                }
                Err(slot) => {
                    let field = binding(word_or_slice, change.timing, &change.options, None);
                    sync.bindings.insert(slot, (index, field));
                }
            }
            if change.options.grow_line {
                let entry = line_edits.entry(line_idx).or_insert_with(|| LineEdit {
                    range: line.range(),
                    timing: None,
                    kept: line.kept,
                    confidence: line.confidence.as_deref().map(str::to_owned),
                    dirty: false,
                });
                let expanded = match entry.range {
                    None => Some((start, end)),
                    Some((a, b)) if start < a || end > b => Some((start.min(a), end.max(b))),
                    _ => None,
                };
                if let Some((a, b)) = expanded {
                    entry.range = Some((a, b));
                    entry.timing = Some(format!("{a:06}..{b:06}"));
                    entry.dirty = true;
                }
            }
        }
    }

    let mut patches: Vec<Patch<'_>> = Vec::with_capacity(line_edits.len() + sync_edits.len());
    for (line_idx, edit) in &line_edits {
        if !edit.dirty {
            continue;
        }
        let line = &document.lines[*line_idx];
        let row = line_spans[*line_idx]
            .as_ref()
            .expect("validated line row");
        let (_, raw) = lex(&source[row.clone()], 1).expect("validated lyric row");
        let timing = edit.timing.as_deref().expect("dirty line timing");
        patches.push(Patch {
            range: row.start..row.start + raw.len(),
            is_replace: true,
            insert_label: "",
            text: line.canonical_row(timing, edit.kept, edit.confidence.as_deref()),
        });
    }

    let fallback_insert = default_sync_insert.unwrap_or(source.len());
    for (line_idx, sync) in &sync_edits {
        let line = &document.lines[*line_idx];
        let mut row_text = format!("sync {}", line.label);
        for (_, field) in &sync.bindings {
            row_text.push(' ');
            row_text.push_str(field);
        }
        if let Some((start, raw_len)) = sync.existing {
            patches.push(Patch {
                range: start..start + raw_len,
                is_replace: true,
                insert_label: "",
                text: row_text,
            });
        } else {
            let insert_at = existing_syncs
                .iter()
                .find(|(existing_label, _)| {
                    decimal_cmp(&existing_label[1..], &line.label[1..]).is_gt()
                })
                .map_or(fallback_insert, |(_, pos)| *pos);
            row_text.push('\n');
            patches.push(Patch {
                range: insert_at..insert_at,
                is_replace: false,
                insert_label: &line.label,
                text: row_text,
            });
        }
    }

    patches.sort_by(|a, b| {
        a.range
            .start
            .cmp(&b.range.start)
            .then(a.is_replace.cmp(&b.is_replace))
            .then_with(|| {
                if !a.is_replace && !b.is_replace {
                    decimal_cmp(&a.insert_label[1..], &b.insert_label[1..])
                } else {
                    Ordering::Equal
                }
            })
    });

    let mut text = String::with_capacity(source.len() + 64);
    let mut cursor = 0;
    for patch in patches {
        text.push_str(&source[cursor..patch.range.start]);
        text.push_str(&patch.text);
        cursor = patch.range.end;
    }
    text.push_str(&source[cursor..]);

    let edited = parse(&text)?;
    Ok((text, edited))
}

fn binding_index(field: &str) -> (u16, u16) {
    let target = binding_parts(field).unwrap().0;
    let (word, slice) = target.split_once('.').unwrap_or((target, "0"));
    (word.parse().unwrap(), slice.parse().unwrap())
}

fn binding(
    target: &str,
    timing: &str,
    options: &RetimeOptions<'_>,
    current: Option<(bool, Option<&str>)>,
) -> String {
    let (kept, confidence) = options.kept.map_or_else(
        || current.unwrap_or((false, None)),
        |kept| (kept, options.confidence),
    );
    let marker = if kept { '=' } else { ':' };
    let mut field = format!("{target}{marker}{timing}");
    if let Some(confidence) = confidence {
        field.push_str(&format!("({confidence})"));
    }
    field
}
