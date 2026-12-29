use super::{
    bidi_control, binding_parts, err, forbidden, lex, parse, parse_bytes, quote, untimed_row,
    word_spans, Detail, Document, DroppedEditItem, ParseError, Segment, PHYSICAL_LINE_LIMIT, R,
    WORD_LIMIT,
};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

/// Return the edited source text and its validated document.
/// Request errors are at 1:1. Drop warnings point into the input.
/// Diagnostics from validating the edit point into the edited layout.
pub fn edit(input: &[u8], pointer: &str, text: &str) -> R<(String, Document)> {
    let document = parse_bytes(input)?;
    if document.has_forward_content() {
        return Err(err("E_FORWARD_EDIT", 1, 1));
    }
    let source = std::str::from_utf8(input).expect("validated DSL");
    let &line_index = document
        .line_indices
        .get(pointer)
        .ok_or_else(|| err("E_POINTER", 1, 1))?;
    let line = &document.lines[line_index];
    if line.text == text {
        return Ok((source.to_owned(), document));
    }
    if text.chars().any(|c| forbidden(c) && !bidi_control(c)) {
        return Err(err("E_EDIT_TEXT", 1, 1));
    }

    let mut last_meta_row = 0;
    let mut has_words_meta = false;
    let (line_row, original) = source
        .split_terminator('\n')
        .enumerate()
        .find(|&(index, row)| {
            if row.starts_with("meta ") {
                last_meta_row = index;
                has_words_meta |= row.starts_with("meta words ");
            }
            row.strip_prefix(pointer)
                .is_some_and(|s| s.starts_with(' '))
        })
        .expect("validated lyric row");
    let output_line = line_row + 1 + usize::from(!has_words_meta);
    let (fields, raw) = lex(original, output_line).expect("validated lyric row");
    let comment = &original[raw.len()..];
    if text.len() > PHYSICAL_LINE_LIMIT {
        return Err(err("E_PHYSICAL_LINE_LIMIT", output_line, 1));
    }
    // An untimed line (`l<N> "<text>"`) has no range field: its row stays untimed, and its text is the second field.
    let untimed = line.range().is_none();
    let mut lyric_row = if untimed {
        untimed_row(pointer, text)
    } else {
        format!("{pointer} {} {}", fields[1].value, quote(text))
    };
    if let Some(confidence) = &line.confidence {
        lyric_row.push(' ');
        lyric_row.push_str(confidence);
    }
    if lyric_row.len() + comment.len() > PHYSICAL_LINE_LIMIT {
        return Err(err("E_PHYSICAL_LINE_LIMIT", output_line, 1));
    }
    let new: Vec<_> = word_spans(text)
        .take(WORD_LIMIT + 1)
        .map(|(word, _, _)| word)
        .collect();
    if new.len() > WORD_LIMIT {
        return Err(err(
            "E_WORD_LIMIT",
            output_line,
            fields[if untimed { 1 } else { 2 }].col,
        ));
    }
    let old: Vec<_> = word_spans(&line.text).map(|(word, _, _)| word).collect();
    let indices = align(&old, &new);
    let moved_or_removed = (1..indices.len()).any(|word| indices[word] != Some(word));
    for (index, &word) in old.iter().enumerate() {
        if document.slices.contains_key(&(line_index, index + 1))
            && indices[index + 1].map(|i| new[i - 1]) != Some(word)
        {
            return Err(reference_error());
        }
    }
    let remap = WordRemap {
        document: &document,
        label: pointer,
        line_index,
        indices: &indices,
    };
    let old_total: usize = document.lines.iter().map(|l| l.word_count).sum();
    let total = old_total - old.len() + new.len();
    let words_row = format!("meta words \"{total}\"");
    let mut edited = String::with_capacity(source.len());
    let mut expressions = HashSet::new();
    let mut drops = Vec::new();
    for (index, row) in source.split_terminator('\n').enumerate() {
        if index == line_row {
            push_row(&mut edited, &lyric_row, comment);
        } else if row.starts_with("meta words ") && total != old_total {
            let (_, raw) = lex(row, index + 1).expect("validated words assertion");
            push_row(&mut edited, &words_row, &row[raw.len()..]);
        } else {
            remap.push_row(&mut edited, row, index + 1, &mut expressions, &mut drops)?;
        }
        if index == last_meta_row && !has_words_meta {
            push_row(&mut edited, &words_row, "");
        }
    }
    let mut result = parse(&edited)?;
    if moved_or_removed {
        remap.check_expression_precedence(&result)?;
    }
    result.warnings.extend(drops);
    Ok((edited, result))
}

fn reference_error() -> ParseError {
    err("E_EDIT_REFERENCE", 1, 1)
}

fn dropped(kind: &'static str, pointer: String, line: usize, column: usize) -> ParseError {
    ParseError {
        detail: Some(Box::new(Detail::Dropped(DroppedEditItem { kind, pointer }))),
        ..err("W_EDIT_DROPPED", line, column)
    }
}

fn push_row(output: &mut String, statement: &str, comment: &str) {
    if !statement.is_empty() || !comment.is_empty() {
        output.push_str(statement);
        output.push_str(if statement.is_empty() {
            comment.trim_start_matches(' ')
        } else {
            comment
        });
        output.push('\n');
    }
}

// Minimize edit cost, then maximize exact matches. At equal scores, pair the
// heads before adding a word, and add before removing. The one-based map
// leaves removed words without a destination.
fn align(old: &[&str], new: &[&str]) -> Vec<Option<usize>> {
    // A cost step outweighs all possible exact matches at the word limit.
    const EDIT: i32 = WORD_LIMIT as i32 + 1;
    let width = new.len() + 1;
    let mut scores = vec![0; (old.len() + 1) * width];
    for i in 0..old.len() {
        scores[i * width + new.len()] = (old.len() - i) as i32 * EDIT;
    }
    for j in 0..new.len() {
        scores[old.len() * width + j] = (new.len() - j) as i32 * EDIT;
    }
    let pair_cost = |i, j| if old[i] == new[j] { -1 } else { EDIT };
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            let cell = i * width + j;
            scores[cell] = (pair_cost(i, j) + scores[cell + width + 1])
                .min(EDIT + scores[cell + 1].min(scores[cell + width]));
        }
    }

    let mut indices = vec![None; old.len() + 1];
    let (mut i, mut j) = (0, 0);
    while i < old.len() && j < new.len() {
        let cell = i * width + j;
        if scores[cell] == pair_cost(i, j) + scores[cell + width + 1] {
            indices[i + 1] = Some(j + 1);
            i += 1;
            j += 1;
        } else if scores[cell] == EDIT + scores[cell + 1] {
            j += 1;
        } else {
            i += 1;
        }
    }
    indices
}

struct WordRemap<'a> {
    document: &'a Document,
    label: &'a str,
    line_index: usize,
    indices: &'a [Option<usize>],
}

struct WordExpression<'a> {
    before: &'a Segment,
    after: &'a Segment,
    last_word: usize,
    tokens: Vec<&'a str>,
}

impl WordRemap<'_> {
    fn word<'a>(&self, pointer: &'a str) -> Option<(usize, &'a str)> {
        let rest = pointer.strip_prefix(self.label)?.strip_prefix('.')?;
        Some(word_and_slice(rest))
    }

    fn atomic<'a>(&self, pointer: &'a str) -> Option<Cow<'a, str>> {
        let Some((old, slice)) = self.word(pointer) else {
            return Some(Cow::Borrowed(pointer));
        };
        let new = self.indices[old]?;
        Some(if new == old {
            Cow::Borrowed(pointer)
        } else {
            Cow::Owned(format!("{}.{new}{slice}", self.label))
        })
    }

    fn target<'a>(&self, pointer: &'a str) -> R<Option<Cow<'a, str>>> {
        let Some((start, end)) = pointer.split_once("..") else {
            return Ok(self.atomic(pointer));
        };
        let first = self.span_end(start, end, true)?;
        let last = self.span_end(end, start, false)?;
        Ok(Some(if first == start && last == end {
            Cow::Borrowed(pointer)
        } else if first == last {
            first
        } else {
            Cow::Owned(format!("{first}..{last}"))
        }))
    }

    fn span_end<'a>(&self, endpoint: &'a str, other: &str, forward: bool) -> R<Cow<'a, str>> {
        if let Some(mapped) = self.atomic(endpoint) {
            return Ok(mapped);
        }
        // Removing a word with declared slices has already failed, so a
        // removed endpoint can only be a whole word.
        let (word, _) = self.word(endpoint).unwrap();
        let other_word = self.word(other).map(|(index, _)| index);
        let nearest = if forward {
            let last = other_word.unwrap_or(self.indices.len() - 1);
            self.indices[word..=last].iter().flatten().next()
        } else {
            let first = other_word.unwrap_or(1);
            self.indices[first..=word].iter().rev().flatten().next()
        };
        if let Some(new) = nearest {
            return Ok(Cow::Owned(format!("{}.{new}", self.label)));
        }
        if other_word.is_some() {
            return Err(reference_error());
        }

        // The original span crosses lines. Look inward through its original
        // words, skipping empty lines, up to and including the other endpoint.
        let other_line = self.document.line_indices[other.split_once('.').unwrap().0];
        let lines = &self.document.lines;
        let nearest = if forward {
            lines[self.line_index + 1..=other_line]
                .iter()
                .find(|line| line.word_count > 0)
                .map(|line| (&line.label, 1))
        } else {
            lines[other_line..self.line_index]
                .iter()
                .rev()
                .find(|line| line.word_count > 0)
                .map(|line| (&line.label, line.word_count))
        };
        nearest
            .map(|(label, word)| Cow::Owned(format!("{label}.{word}")))
            .ok_or_else(reference_error)
    }

    fn push_row(
        &self,
        out: &mut String,
        row: &str,
        line: usize,
        expressions: &mut HashSet<String>,
        drops: &mut Vec<ParseError>,
    ) -> R<()> {
        let head = row.split([' ', '#']).next().unwrap();
        if head.starts_with("x-") {
            let rest = row.split_once(' ').unwrap().1;
            if !rest.starts_with('"') {
                let (pointer, rest) = rest.split_once(' ').unwrap();
                // Only the format-level pointer is editable. Its payload and
                // comment stay opaque, including their exact spellings.
                let mapped = pointer
                    .split("..")
                    .map(|endpoint| self.atomic(endpoint).ok_or_else(reference_error))
                    .collect::<R<Vec<_>>>()?
                    .join("..");
                if mapped != pointer {
                    out.push_str(head);
                    out.push(' ');
                    out.push_str(&mapped);
                    out.push(' ');
                    push_row(out, rest, "");
                    return Ok(());
                }
            }
        }
        if !matches!(head, "slices" | "sync" | "expr" | "rel" | "stage") {
            out.push_str(row);
            out.push('\n');
            return Ok(());
        }

        let (tokens, raw) = lex(row, line).expect("validated row");
        let fields: Vec<_> = tokens.iter().map(|token| token.value.as_str()).collect();
        let position = |i: usize| tokens[i].col;
        let changed = match head {
            "slices" => self.atomic(fields[1]).and_then(|pointer| {
                (pointer != fields[1]).then(|| {
                    let parts: Vec<_> = fields[2..].iter().map(|part| quote(part)).collect();
                    format!("slices {pointer} {}", parts.join(" "))
                })
            }),
            "sync" if fields[1] == self.label => self.sync(&fields, line, position, drops)?,
            "expr" if fields[1].split('.').next() == Some(self.label) => {
                self.expression(&fields, expressions)?
            }
            "rel" => self.group("rel", &fields, line, position, drops)?,
            "stage" => self.group("stage", &fields, line, position, drops)?,
            _ => None,
        };
        if let Some(changed) = changed {
            push_row(out, &changed, &row[raw.len()..]);
        } else {
            out.push_str(row);
            out.push('\n');
        }
        Ok(())
    }

    fn sync(
        &self,
        fields: &[&str],
        line: usize,
        column: impl Fn(usize) -> usize,
        drops: &mut Vec<ParseError>,
    ) -> R<Option<String>> {
        let mut changed = false;
        let mut kept_binding = false;
        let mut row = fields[..2].join(" ");
        let header_len = row.len();
        for (index, field) in fields.iter().enumerate().skip(2) {
            let (target, kept, _) = binding_parts(field).unwrap();
            kept_binding |= kept;
            let (old, slice) = word_and_slice(target);
            if let Some(new) = self.indices[old] {
                changed |= new != old;
                row.push_str(&format!(" {new}{slice}{}", &field[target.len()..]));
            } else {
                changed = true;
                drops.push(dropped(
                    "sync",
                    format!("{}.{target}", self.label),
                    line,
                    column(index),
                ));
            }
        }
        if row.len() == header_len {
            if kept_binding {
                return Err(reference_error());
            }
            row.clear();
        }
        Ok(changed.then_some(row))
    }

    fn expression(&self, fields: &[&str], seen: &mut HashSet<String>) -> R<Option<String>> {
        let mut groups = Vec::new();
        let mut changed = false;
        let mut rest = &fields[1..];
        while let Some((&target, tail)) = rest.split_first() {
            let length = tail
                .iter()
                .take_while(|field| field.starts_with(['@', '+', '~']))
                .count();
            let mapped = self.target(target)?.ok_or_else(reference_error)?;
            changed |= mapped != target;
            if !seen.insert(mapped.to_string()) {
                return Err(reference_error());
            }
            groups.push((mapped, &tail[..length]));
            rest = &tail[length..];
        }
        Ok(changed.then(|| {
            // Inside one scope, for a shared start coordinate, endpoint order
            // is span-length order. The line's own target sorts first.
            let coordinate = |pointer: &str| {
                self.word(pointer).map_or((0, 0), |(word, slice)| {
                    (word, slice.get(1..).map_or(0, |n| n.parse().unwrap()))
                })
            };
            groups.sort_by_key(|(target, _)| {
                let (start, end) = target.split_once("..").unwrap_or((target, target));
                (coordinate(start), coordinate(end))
            });
            let mut row = String::from("expr");
            for (target, tokens) in groups {
                row.push(' ');
                row.push_str(&target);
                row.push(' ');
                row.push_str(&tokens.join(" "));
            }
            row
        }))
    }

    fn check_expression_precedence(&self, edited: &Document) -> R<()> {
        let label = &self.document.lines[self.line_index].key_label;
        // Slice endpoints survive unchanged or the edit has already failed.
        // Their relative order, and the higher precedence of slice grain,
        // are stable. Only word-grain groups can change order by contraction.
        let word_groups = |s: &&Segment| {
            s.rank == 1
                && s.key.section == 1
                && s.key.label == *label
                && s.key.word != 0
                && s.key.slice == 0
        };
        let after: HashMap<_, _> = edited
            .segments
            .iter()
            .filter(word_groups)
            .map(|s| (s.row.split_once(' ').unwrap().0, s))
            .collect();
        let mut groups = Vec::new();
        for before in self.document.segments.iter().filter(word_groups) {
            let target = before.row.split_once(' ').unwrap().0;
            let mapped = self.target(target)?.ok_or_else(reference_error)?;
            let (_, last) = target.split_once("..").unwrap_or((target, target));
            groups.push(WordExpression {
                before,
                after: after[mapped.as_ref()],
                last_word: self.word(last).unwrap().0,
                tokens: before.row.split(' ').skip(1).collect(),
            });
        }
        groups.sort_by_key(|group| group.before.expression_order());
        let before = 0..groups.len();
        let mut after: Vec<_> = before.clone().collect();
        after.sort_by_key(|&index| groups[index].after.expression_order());
        if before.clone().eq(after.iter().copied()) {
            return Ok(());
        }
        for word in (1..self.indices.len()).filter(|&word| self.indices[word].is_some()) {
            // Remapping preserves which surviving words each span covers.
            // Compare the authored groups that win, even for identical tokens.
            if expression_winners(&groups, before.clone().rev(), word)
                != expression_winners(&groups, after.iter().rev().copied(), word)
            {
                return Err(reference_error());
            }
        }
        Ok(())
    }

    fn group(
        &self,
        kind: &'static str,
        fields: &[&str],
        line: usize,
        column: impl Fn(usize) -> usize,
        drops: &mut Vec<ParseError>,
    ) -> R<Option<String>> {
        let relation = kind == "rel";
        let start = if relation { 3 } else { 2 };
        let end = fields[start..]
            .iter()
            .position(|field| field.starts_with('~'))
            .map_or(fields.len(), |index| start + index);
        let mut changed = false;
        let mut targets = Vec::new();
        for (i, &target) in fields.iter().enumerate().take(end).skip(start) {
            let mapped = self.target(target)?;
            changed |= mapped.as_deref() != Some(target);
            if let Some(mapped) = mapped {
                targets.push(mapped);
            } else {
                drops.push(dropped(kind, target.into(), line, column(i)));
            }
        }
        if !changed {
            return Ok(None);
        }
        if targets.is_empty()
            || relation
                && (targets.len() < 2
                    || targets.iter().collect::<HashSet<_>>().len() != targets.len())
        {
            return Err(reference_error());
        }
        let row = fields[..start]
            .iter()
            .copied()
            .chain(targets.iter().map(Cow::as_ref))
            .chain(fields[end..].iter().copied())
            .collect::<Vec<_>>()
            .join(" ");
        Ok(Some(row))
    }
}

fn expression_winners<'a>(
    groups: &[WordExpression<'a>],
    order: impl Iterator<Item = usize>,
    word: usize,
) -> [Vec<(&'a str, usize)>; 3] {
    let mut seen = HashSet::new();
    let mut result = [Vec::new(), Vec::new(), Vec::new()];
    for index in order {
        let group = &groups[index];
        if (usize::from(group.before.key.word)..=group.last_word).contains(&word) {
            for &token in group.tokens.iter().rev() {
                let (slot, name) = match token.as_bytes()[0] {
                    b'@' => (0, "@"),
                    b'+' => (1, token.split('(').next().unwrap()),
                    _ => (2, token.split('(').next().unwrap()),
                };
                if seen.insert(name) {
                    result[slot].push((token, index));
                }
            }
        }
    }
    result
}

fn word_and_slice(target: &str) -> (usize, &str) {
    let word_end = target.find('.').unwrap_or(target.len());
    (target[..word_end].parse().unwrap(), &target[word_end..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{canonicalize, from_json_projection, to_json_projection, visit_sync_bindings};
    use std::fmt::Write;

    fn source(lyric: &str, rows: &str) -> String {
        format!("lrsync v1\nsection verse\nl1 =000000..001000 \"{lyric}\"\n{rows}")
    }

    #[test]
    fn edit_refuses_preserved_content_but_accepts_known_future_documents() {
        let known = source("voro neli zef", "").replacen("lrsync v1", "lrsync v9", 1);
        let input = format!("{known}zap l1.2\n");
        for text in [
            "neli zef",
            "neli voro zef",
            "voro neli zef tiv",
            "vora neli zef",
            "voro neli zef",
        ] {
            rejects(&input, "l1", text, "E_FORWARD_EDIT");
        }
        let (edited, document) = edit_line(&known, "vora neli zef");
        assert!(edited.starts_with("lrsync v9\n"));
        assert!(document.warnings().is_empty());
    }

    fn edit_line(source: &str, lyric: &str) -> (String, Document) {
        edit(source.as_bytes(), "l1", lyric).unwrap()
    }

    fn rejects(source: &str, pointer: &str, lyric: &str, code: &'static str) {
        assert_eq!(
            edit(source.as_bytes(), pointer, lyric).unwrap_err(),
            err(code, 1, 1)
        );
    }

    #[test]
    fn repeated_word_correction_keeps_both_bindings() {
        let timing = "sync l1 1=000000..000300 2=000400..000700 3:000800..001000(.70)\n";
        let input = source("voro voro neli", timing);
        assert_eq!(
            edit_line(&input, "vora voro neli").0.lines().last(),
            Some(timing.trim_end())
        );
    }

    #[test]
    fn repeated_word_corrections_keep_slices_on_the_unchanged_twin() {
        let rows = "slices l1.3 \"vo\" \"ro\"\nsync l1 3.1=000400..000500\n";
        let input = source("voro voro voro", rows);
        for correction in ["vora voro voro", "voro vora voro"] {
            let (text, document) = edit_line(&input, correction);
            assert!(text.ends_with(rows));
            assert!(document.warnings().is_empty());
        }
    }

    #[test]
    fn every_single_correction_keeps_its_index_among_repeats() {
        let mut checked = 0;
        for len in 2..=6 {
            for bits in 0..1 << len {
                let old: Vec<_> = (0..len)
                    .map(|i| if bits & (1 << i) == 0 { "la" } else { "na" })
                    .collect();
                for i in 0..len {
                    let mut new = old.clone();
                    new[i] = if old[i] == "la" { "na" } else { "la" };
                    let map = align(&old, &new);
                    assert!(
                        (1..=len).all(|word| map[word] == Some(word)),
                        "{old:?} -> {new:?}"
                    );
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 640);
    }

    #[test]
    fn removed_expression_group_refuses_even_in_a_shared_row() {
        for marks in [
            "expr l1 @tension l1.2 +accent\n",
            "expr l1 @tension\nexpr l1.2 +accent\n",
        ] {
            rejects(
                &source("voro neli zef", marks),
                "l1",
                "voro zef",
                "E_EDIT_REFERENCE",
            );
        }
    }

    #[test]
    fn contracted_expression_cannot_change_the_profile_winner() {
        let input = source("voro neli zef", "expr l1.1..l1.3 @legato l1.2 @staccato\n");
        rejects(&input, "l1", "neli zef", "E_EDIT_REFERENCE");
    }

    #[test]
    fn contracted_expression_checks_mode_and_intent_composition_across_rows() {
        for (outer, inner) in [
            ("+swell(.70)", "+swell(.20)"),
            ("~drift(left)", "~drift(right)"),
            ("@legato", "@legato"),
            ("+swell", "+accent"),
        ] {
            let rows = format!("expr l1.2 {inner}\nexpr l1.1..l1.3 {outer}\n");
            rejects(
                &source("voro neli zef", &rows),
                "l1",
                "neli zef",
                "E_EDIT_REFERENCE",
            );
        }
        let input = source(
            "voro neli zef",
            "expr l1.2 +accent\nexpr l1.1..l1.3 @legato\n",
        );
        assert!(edit_line(&input, "neli zef")
            .0
            .ends_with("expr l1.1 +accent\nexpr l1.1..l1.2 @legato\n"));
    }

    #[test]
    fn edit_refuses_to_empty_a_sync_row_with_kept_timing() {
        let rows = "sync l1 2=000400..000700 # timing\n";
        rejects(&source("voro neli", rows), "l1", "voro", "E_EDIT_REFERENCE");
        let proposed = source("voro neli", &rows.replace('=', ":"));
        let (text, document) = edit_line(&proposed, "voro");
        assert!(text.ends_with("\n# timing\n"));
        assert_eq!(document.warnings(), [dropped("sync", "l1.2".into(), 4, 9)]);
    }

    #[test]
    fn swap_keeps_one_equal_word_and_names_the_dropped_binding() {
        let input = source(
            "voro neli",
            "sync l1 1=000000..000300 2:000400..000700(.70)\n",
        );
        let (edited, document) = edit_line(&input, "neli voro");
        assert!(edited.ends_with("sync l1 2=000000..000300\n"));
        assert_eq!(
            document
                .warnings()
                .iter()
                .map(|w| w.to_string())
                .collect::<Vec<_>>(),
            ["W_EDIT_DROPPED at 4:26 (sync l1.2)"]
        );
    }

    #[test]
    fn correction_keeps_timing_marks_and_layer() {
        let input = source(
            "voro neli zef",
            "sync l1 1=000000..000400 2:000100..000300(.77) 3:000400..000600\n\
             expr l1.1 +accent l1.2 +backing\n\
             rel rhyme pair l1.1 l1.3\n\
             stage group l1.1 l1.2 ~drift\n",
        );
        let (edited, document) = edit_line(&input, "vora nelu zef");
        assert_eq!(
            edited,
            input.replace("voro neli zef", "vora nelu zef").replacen(
                '\n',
                "\nmeta words \"3\"\n",
                1
            )
        );
        assert!(document.lines[0].kept);
        assert_eq!(document.lines[0].timing_range, Some((0, 1000)));
        let mut bindings = Vec::new();
        visit_sync_bindings(&document, |b| {
            bindings.push((b.word, b.start, b.end, b.kept, b.confidence, b.parallel));
        });
        assert_eq!(
            bindings,
            [
                (1, 0, 400, true, None, false),
                (2, 100, 300, false, Some(".77"), true),
                (3, 400, 600, false, None, false),
            ]
        );
        document.check_strict().unwrap();
    }

    #[test]
    fn insertion_moves_bindings_spans_and_marks_referencing_the_edited_line() {
        let input = source(
            "voro neli zef",
            "l7 001000..002000 \"goru sivo\"\n\
             sync l1 1=000000..000200 2:000200..000400(.74) 3:000400..000600\n\
             sync l7 2:001100..001200 # other timing\n\
             expr l1.2..l1.3 +swell l1.1 +accent # local marks\n\
             expr l7.2 +fade l7.1 +impact # authored order\n\
             rel rhyme pair l1.2 l1.3..l7.2 l7.1\n\
             stage group l7.1 l1.3 ~drift\n",
        );
        let (edited, document) = edit_line(&input, "voro garu neli zef");
        assert_eq!(
            edited,
            input
                .replacen('\n', "\nmeta words \"6\"\n", 1)
                .replace("voro neli zef", "voro garu neli zef")
                .replace("2:000200..000400(.74) 3:", "3:000200..000400(.74) 4:")
                .replace(
                    "l1.2..l1.3 +swell l1.1 +accent",
                    "l1.1 +accent l1.3..l1.4 +swell"
                )
                .replace("l1.2 l1.3..l7.2", "l1.3 l1.4..l7.2")
                .replace("l7.1 l1.3 ~drift", "l7.1 l1.4 ~drift")
        );
        let canonical = canonicalize(&document);
        parse(&canonical).unwrap().check_strict().unwrap();
        let json = to_json_projection(&document).unwrap();
        let projected = from_json_projection(&json).unwrap();
        assert_eq!(canonicalize(&projected), canonical);
        assert_eq!(to_json_projection(&projected).unwrap(), json);
    }

    #[test]
    fn deletion_drops_a_binding_and_contracts_or_removes_targets() {
        let input = source(
            "voro neli zef tiv",
            "sync l1 2=000000..000200 3:000200..000400 4:000400..000600\n\
             expr l1.2..l1.4 +swell\n\
             rel rhyme pair l1.1 l1.2 l1.2..l1.3\n\
             stage group l1.2 l1.2..l1.3 ~drift\n",
        );
        let (edited, document) = edit_line(&input, "voro zef tiv");
        assert!(edited.ends_with(
            "sync l1 2:000200..000400 3:000400..000600\n\
             expr l1.2..l1.3 +swell\n\
             rel rhyme pair l1.1 l1.2\n\
             stage group l1.2 ~drift\n"
        ));
        assert_eq!(
            document
                .warnings()
                .iter()
                .map(|w| w.to_string())
                .collect::<Vec<_>>(),
            [
                "W_EDIT_DROPPED at 4:9 (sync l1.2)",
                "W_EDIT_DROPPED at 6:21 (rel l1.2)",
                "W_EDIT_DROPPED at 7:13 (stage l1.2)",
            ]
        );
    }

    #[test]
    fn opposite_span_endpoint_moves_across_empty_lines() {
        let input = source(
            "voro",
            "l3 001000..002000 \"\"\n\
             l7 002000..003000 \"goru sivo\"\n\
             rel rhyme across l1.1..l7.2 l7.2\n",
        );
        assert!(edit_line(&input, "")
            .0
            .ends_with("rel rhyme across l7.1..l7.2 l7.2\n"));
        let input = source(
            "voro neli zef",
            "l3 001000..002000 \"\"\n\
             l7 002000..003000 \"goru\"\n\
             stage across l1.2..l7.1\n",
        );
        assert!(edit(input.as_bytes(), "l7", "")
            .unwrap()
            .0
            .ends_with("stage across l1.2..l1.3\n"));
    }

    #[test]
    fn lost_targets_and_collisions_refuse_the_edit() {
        for row in [
            "expr l1.2 +accent\n",
            "stage group l1.2 ~drift\n",
            "rel rhyme pair l1.2 l1.4\n",
            "stage group l1.2..l1.3 l1.4\n",
            "expr l1.1..l1.2 +backing\nexpr l1.1 +accent\n",
            "rel rhyme pair l1.1..l1.2 l1.1 l1.4\n",
        ] {
            let input = source("voro neli zef tiv", row);
            let original = input.as_bytes().to_vec();
            rejects(&input, "l1", "voro tiv", "E_EDIT_REFERENCE");
            assert_eq!(input.as_bytes(), original);
        }
    }

    #[test]
    fn slice_declarations_reject_changed_words_and_move_with_equal_words() {
        let input = source(
            "voro neli zef",
            "slices l1.2 \"\\u{006E}e\" \"li\" # syllables\n\
             sync l1 2.1=000000..000200 2.2:000200..000300(.77)\n\
             expr l1.2.1..l1.2.2 +swell\n\
             stage group l1.2.2\n",
        );
        rejects(&input, "l1", "voro nelo zef", "E_EDIT_REFERENCE");
        rejects(&input, "l1", "voro zef", "E_EDIT_REFERENCE");
        assert!(edit_line(&input, "voro mozu neli zef").0.ends_with(
            "slices l1.3 \"ne\" \"li\" # syllables\n\
             sync l1 3.1=000000..000200 3.2:000200..000300(.77)\n\
             expr l1.3.1..l1.3.2 +swell\n\
             stage group l1.3.2\n"
        ));
    }

    #[test]
    fn equal_decoded_text_returns_original_bytes_without_meta_insertion() {
        let input = source(" \\u{0076}oro\\u{20}neli  #zef ", "\n# tail\n\n");
        assert_eq!(
            edit_line(&input, " voro neli  #zef "),
            (input.clone(), parse(&input).unwrap())
        );
    }

    #[test]
    fn metadata_and_comments_keep_their_presentation() {
        let input = concat!(
            "lrsync v1\n# verso\nmeta title \"\\u{0076}oro\" # metadata\n",
            "meta words \"\\u{0031}\"# count\n\nsection verse\n",
            "l1 000000..001000 \"voro#neli\" .79 # line\n\n",
            "sync l1 1:000000..000200 # timing\n\n",
        );
        let (edited, _) = edit_line(input, "");
        assert_eq!(
            edited,
            concat!(
                "lrsync v1\n# verso\nmeta title \"\\u{0076}oro\" # metadata\n",
                "meta words \"0\"# count\n\nsection verse\n",
                "l1 000000..001000 \"\" .79 # line\n\n# timing\n\n",
            ),
        );
        let no_count = input.replace("meta words \"\\u{0031}\"# count\n", "");
        assert_eq!(
            edit_line(&no_count, "neli").0,
            no_count
                .replace("# metadata\n", "# metadata\nmeta words \"1\"\n")
                .replace("voro#neli", "neli")
        );
        let one_word = edit_line(input, "zelu").0;
        assert!(one_word.contains("meta words \"\\u{0031}\"# count\n"));
        assert!(
            !edit_line(&source("voro", "sync l1 1:000000..000200\n"), "")
                .0
                .contains("\nsync ")
        );
    }

    #[test]
    fn scoped_extension_moves_only_its_pointer() {
        let input = source("voro neli zef", "x-example l1.2 \"\\u{000041}\" # vendor\n");
        assert!(edit_line(&input, "voro nelu zef")
            .0
            .ends_with("x-example l1.2 \"\\u{000041}\" # vendor\n"));
        assert!(edit_line(&input, "voro garu neli zef")
            .0
            .ends_with("x-example l1.3 \"\\u{000041}\" # vendor\n"));
        rejects(&input, "l1", "voro zef", "E_EDIT_REFERENCE");
        let span = source(
            "voro neli zef",
            "x-example l1.2..l1.3 \"\\u{000041}\" # vendor\n",
        );
        assert!(edit_line(&span, "voro garu neli zef")
            .0
            .ends_with("x-example l1.3..l1.4 \"\\u{000041}\" # vendor\n"));
        rejects(&span, "l1", "voro zef", "E_EDIT_REFERENCE");
    }

    #[test]
    fn request_diagnostics_and_edited_dsl_diagnostics_are_distinct() {
        let input = source("neli", "sync l1 1=000000..000200\n");
        for pointer in ["verse", "l1.1", "l1.1.1", "l1..l2", "l01", "l9"] {
            rejects(&input, pointer, "nelu", "E_POINTER");
        }
        for illegal in [
            "ne\nlu", "ne\rlu", "ne\tlu", "\u{2028}", "\u{fdd0}", "\u{feff}",
        ] {
            rejects(&input, "l1", illegal, "E_EDIT_TEXT");
        }
        let escaped = "ne\"lu \\zef\u{202e}";
        let (edited, parsed) = edit_line(&input, escaped);
        assert!(edited.contains(r#""ne\"lu \\zef\u{202E}""#));
        assert_eq!(parsed.lines[0].text, escaped);
        assert_eq!(
            edit(input.as_bytes(), "l1", "\u{4e00}").unwrap_err(),
            err("E_BOUNDARIES", 5, 9)
        );
        assert!(edit_line(&source("neli", ""), "\u{4e00}")
            .0
            .contains("\u{4e00}"));
        assert_eq!(
            edit(input.as_bytes(), "l1", &"neli ".repeat(513)).unwrap_err(),
            err("E_WORD_LIMIT", 4, 20)
        );
        assert_eq!(
            edit(input.as_bytes(), "l1", &"n".repeat(16_384)).unwrap_err(),
            err("E_PHYSICAL_LINE_LIMIT", 4, 1)
        );
    }

    #[test]
    fn equal_words_and_tied_subsequences_align_deterministically() {
        assert_eq!(
            align(&["voro", "neli", "voro"], &["voro", "voro", "neli"]),
            [None, Some(1), Some(3), None]
        );
        assert_eq!(align(&["voro", "voro"], &["voro"]), [None, Some(1), None]);
    }

    // Enumerate paths directly, keeping the first path at an equal score.
    // The production aligner computes suffix scores without enumerating paths.
    fn alignment_oracle(old: &[&str], new: &[&str]) -> Vec<Option<usize>> {
        type Score = (usize, i32);
        fn paths(
            old: &[&str],
            new: &[&str],
            new_word: usize,
            (cost, negative_matches): Score,
            map: &mut Vec<Option<usize>>,
            best: &mut (Score, Vec<Option<usize>>),
        ) {
            if let (Some((&head, old_tail)), Some((&replacement, new_tail))) =
                (old.split_first(), new.split_first())
            {
                let equal = head == replacement;
                map.push(Some(new_word));
                paths(
                    old_tail,
                    new_tail,
                    new_word + 1,
                    (
                        cost + usize::from(!equal),
                        negative_matches - i32::from(equal),
                    ),
                    map,
                    best,
                );
                map.pop();
                paths(
                    old,
                    new_tail,
                    new_word + 1,
                    (cost + 1, negative_matches),
                    map,
                    best,
                );
                map.push(None);
                paths(
                    old_tail,
                    new,
                    new_word,
                    (cost + 1, negative_matches),
                    map,
                    best,
                );
                map.pop();
            } else {
                let score = (cost + old.len() + new.len(), negative_matches);
                if score < best.0 {
                    best.0 = score;
                    best.1.clone_from(map);
                    best.1.resize(map.len() + old.len(), None);
                }
            }
        }
        let mut best = ((usize::MAX, 0), Vec::new());
        paths(old, new, 1, (0, 0), &mut Vec::new(), &mut best);
        best.1
    }

    #[test]
    fn exhaustive_edits_preserve_survivors_and_name_drops() {
        let mut sequences = vec![Vec::new()];
        for len in 1..=4 {
            for mut digits in 0..3usize.pow(len) {
                sequences.push(
                    (0..len)
                        .map(|_| {
                            let word = ["la", "na", "za"][digits % 3];
                            digits /= 3;
                            word
                        })
                        .collect(),
                );
            }
        }
        let mut successes = 0;
        let mut refusals = 0;
        let mut warnings = 0;
        for old in &sequences {
            let mut rows = String::from("l7 001000..002000 \"sivo\"\n");
            let mut bindings = Vec::new();
            let mut pointers = String::new();
            let mut marks = String::new();
            if !old.is_empty() {
                rows.push_str("sync l1");
                for word in 1..=old.len() {
                    let kept = word % 2 == 0;
                    let confidence = (!kept).then_some(".77");
                    let (marker, suffix) = if kept { ('=', "") } else { (':', "(.77)") };
                    let (start, end) = (word as u32 * 10, word as u32 * 10 + 5);
                    write!(rows, " {word}{marker}{start:06}..{end:06}{suffix}").unwrap();
                    write!(pointers, " l1.{word}").unwrap();
                    write!(marks, " l1.{word} +swell(.0{word})").unwrap();
                    bindings.push((start, end, kept, confidence));
                }
                rows.push('\n');
            }
            writeln!(
                rows,
                "rel rhyme pair l1 l7{pointers}\nstage group l7{pointers} ~drift"
            )
            .unwrap();
            let inputs = [
                source(&old.join(" "), &format!("{rows}expr l1 @tension\n")),
                source(&old.join(" "), &format!("{rows}expr l1 @tension{marks}\n")),
            ];
            for new in &sequences {
                let map = alignment_oracle(old, new);
                let mut surviving = Vec::new();
                let mut lost = Vec::new();
                let mut targets = String::new();
                let mut expressions = String::new();
                for (index, destination) in map.into_iter().enumerate() {
                    let word = index + 1;
                    if let Some(destination) = destination {
                        surviving.push((destination, bindings[index]));
                        write!(targets, " l1.{destination}").unwrap();
                        write!(expressions, " l1.{destination} +swell(.0{word})").unwrap();
                    } else {
                        lost.push(format!("l1.{word}"));
                    }
                }

                let replacement = new.join(" ");
                for (protected, input) in inputs.iter().enumerate() {
                    let bytes = input.as_bytes().to_vec();
                    let result = edit(&bytes, "l1", &replacement);
                    if (!lost.is_empty() && protected == 1)
                        || (old.len() >= 2 && surviving.is_empty())
                    {
                        assert_eq!(result.unwrap_err(), reference_error(), "{old:?} -> {new:?}");
                        assert_eq!(bytes, input.as_bytes());
                        refusals += 1;
                        continue;
                    }
                    let (text, document) = result.unwrap();
                    let mut actual = Vec::new();
                    visit_sync_bindings(&document, |b| {
                        actual.push((b.word, (b.start, b.end, b.kept, b.confidence)));
                    });
                    assert_eq!(actual, surviving, "{old:?} -> {new:?}");
                    assert!(text.contains(&format!("rel rhyme pair l1 l7{targets}\n")));
                    assert!(text.contains(&format!("stage group l7{targets} ~drift\n")));
                    let expressions = if protected == 1 {
                        expressions.as_str()
                    } else {
                        ""
                    };
                    assert!(text.ends_with(&format!("expr l1 @tension{expressions}\n")));
                    let expected: Vec<_> = ["sync", "rel", "stage"]
                        .into_iter()
                        .flat_map(|kind| lost.iter().map(move |pointer| (kind, pointer.as_str())))
                        .collect();
                    let actual: Vec<_> = document
                        .warnings()
                        .iter()
                        .map(|warning| {
                            assert_eq!(warning.code, "W_EDIT_DROPPED");
                            let item = warning.dropped().unwrap();
                            (item.kind, item.pointer.as_str())
                        })
                        .collect();
                    assert_eq!(actual, expected, "{old:?} -> {new:?}");
                    warnings += actual.len();
                    successes += 1;
                }
            }
        }
        assert_eq!(successes + refusals, 2 * 121 * 121);
        eprintln!("{successes} successes, {refusals} refusals, {warnings} itemized drops");
    }
}
