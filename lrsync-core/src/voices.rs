//! Kept attribution and portable group precedence for the v1 baseline.
use super::*;
use std::ops::Range;

pub(super) const ROLES: &[&str] = &["primary", "feature", "vocalist", "background-vocalist"];
pub(super) const GROUP_KINDS: &[&str] = &["voice", "section", "stage"];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct GroupRef {
    kind: &'static str,
    id: Rc<str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Voice {
    id: Rc<str>,
    primary: bool,
    intent_count: u16,
    members: Box<[(Box<str>, u32)]>,
    targets: Box<[Box<str>]>,
    line: u32,
    column: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct VoiceData {
    voices: Vec<Voice>,
    positions: HashMap<GroupRef, (u32, u32)>,
    order: Option<Vec<GroupRef>>,
}

// Text coordinates count one slot for each unsliced word or each declared
// slice. A separate line coordinate preserves explicit line-grain coverage.
type Interval = Range<usize>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TextCoverage {
    Addressed,
    StageWithJustify,
    WholeWords,
}

struct Layout {
    words: Vec<Vec<usize>>,
    sections: Vec<usize>,
    end: usize,
}

impl Layout {
    fn new(d: &Document) -> Self {
        let mut end = 0;
        let words = d
            .lines
            .iter()
            .enumerate()
            .map(|(line, row)| {
                (1..=row.word_count)
                    .map(|word| {
                        let start = end;
                        end += d.slices.get(&(line, word)).map_or(1, Vec::len);
                        start
                    })
                    .chain(std::iter::once(0))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let mut next = end;
        let mut words = words;
        for offsets in words.iter_mut().rev() {
            *offsets.last_mut().unwrap() = next;
            next = offsets[0];
        }
        let mut sections = Vec::new();
        for (i, row) in d.lines.iter().enumerate() {
            if row.section_index == sections.len() {
                sections.push(i);
            }
        }
        sections.push(d.lines.len());
        Self {
            words,
            sections,
            end,
        }
    }

    fn target(&self, d: &Document, target: &str, coverage: &mut Coverage, mode: TextCoverage) {
        let (first, last) = target.split_once("..").unwrap_or((target, target));
        let p = atom(first, d, 1, 1, false).expect("validated target");
        let q = atom(last, d, 1, 1, false).expect("validated target");
        let (start, end) = match p.grain {
            0 => {
                let lines = self.sections[d.section_indices[first]]
                    ..self.sections[d.section_indices[last] + 1];
                let start = self.words[lines.start][0];
                let end = *self.words[lines.end - 1].last().unwrap();
                coverage.lines.push(lines);
                (start, end)
            }
            1 => {
                let lines = d.line_indices[first]..d.line_indices[last] + 1;
                let start = self.words[lines.start][0];
                let end = *self.words[lines.end - 1].last().unwrap();
                coverage.lines.push(lines);
                (start, end)
            }
            grain => {
                let first_line = d.line_indices[p.scope.as_ref()];
                let last_line = d.line_indices[q.scope.as_ref()];
                let first_word = usize::from(p.key.word) - 1;
                let last_word = usize::from(q.key.word) - 1;
                let first = &self.words[first_line][first_word..=first_word + 1];
                let last = &self.words[last_line][last_word..=last_word + 1];
                if grain == 2 {
                    (first[0], last[1])
                } else if mode == TextCoverage::WholeWords {
                    // A slice expression classifies a whole word only if this
                    // one expression contains every slice of that word.
                    let start = first[usize::from(p.key.slice != 1)];
                    let end = last[usize::from(usize::from(q.key.slice) == last[1] - last[0])];
                    (start, end)
                } else {
                    (
                        first[0] + usize::from(p.key.slice) - 1,
                        last[0] + usize::from(q.key.slice),
                    )
                }
            }
        };
        if start < end {
            if mode == TextCoverage::StageWithJustify && p.grain < 3 {
                coverage.coarse_text.push(start..end);
            }
            coverage.text.push(start..end);
        }
    }
}

#[derive(Clone, Default)]
struct Coverage {
    text: Vec<Interval>,
    lines: Vec<Interval>,
    coarse_text: Vec<Interval>,
}

impl Coverage {
    fn normalize(&mut self) {
        merge(&mut self.text);
        merge(&mut self.lines);
        merge(&mut self.coarse_text);
        self.text.shrink_to_fit();
        self.lines.shrink_to_fit();
        self.coarse_text.shrink_to_fit();
    }
}

fn group_ref(kind: &'static str, id: &str) -> GroupRef {
    GroupRef {
        kind,
        id: id.into(),
    }
}

pub(super) fn target_lexeme(target: &str) -> bool {
    target.split("..").take(3).count() <= 2
        && target.split("..").all(|atom| {
            if identifier(atom) {
                return true;
            }
            let mut fields = atom.split('.');
            fields
                .next()
                .and_then(|s| s.strip_prefix('l'))
                .is_some_and(positive)
                && fields.next().is_none_or(positive)
                && fields.next().is_none()
        })
}

impl VoiceData {
    pub(super) fn uses_portable_groups(&self, d: &Document) -> bool {
        // Older documents may carry opaque staging intents without portable group rules.
        !self.voices.is_empty()
            || self.order.is_some()
            || d.segments.iter().any(|segment| {
                matches!(segment.rank, 1 | 4)
                    && segment
                        .row
                        .split(' ')
                        .any(|token| name(token) == "~justify")
            })
    }

    pub(super) fn record_group(
        &mut self,
        kind: &'static str,
        id: &str,
        line: usize,
        column: usize,
    ) {
        self.positions
            .insert(group_ref(kind, id), (line as u32, column as u32));
    }

    pub(super) fn parse_row(
        &mut self,
        d: &Document,
        t: &[Token],
        line: usize,
        at: &impl Fn(usize, &'static str) -> ParseError,
        empty_label: &Rc<str>,
        allow_unresolved_boundaries: bool,
    ) -> R<(Segment, bool)> {
        let value = |i: usize| t.get(i).map_or("", |token| token.value.as_str());
        let id = |i| {
            identifier(value(i))
                .then(|| value(i))
                .ok_or_else(|| at(i, "E_IDENTIFIER"))
        };
        let mut needs_boundaries = false;
        let (rank, row) = if value(0) == "voice" {
            let voice_id = id(1)?;
            if self.positions.contains_key(&group_ref("voice", voice_id)) {
                return Err(at(1, "E_VOICE_ID"));
            }
            let role = value(2);
            if !ROLES.contains(&role) {
                return Err(at(2, "E_VOICE_ROLE"));
            }
            let name = value(3);
            if !t.get(3).is_some_and(|t| t.quoted) || name.is_empty() || name.contains('\n') {
                return Err(at(3, "E_VOICE_NAME"));
            }

            let mut i = 4;
            let mut members = Vec::new();
            let mut seen = BTreeSet::new();
            while value(i) == "voice" {
                let member = id(i + 1)?;
                if member == voice_id {
                    return Err(at(i + 1, "E_VOICE_CYCLE"));
                }
                if !seen.insert(member) {
                    return Err(at(i + 1, "E_VOICE_MEMBER_DUP"));
                }
                members.push((member.into(), t[i + 1].col as u32));
                i += 2;
            }
            let mut targets = Vec::new();
            while i < t.len() && !value(i).starts_with('~') {
                let target = value(i);
                if !target_lexeme(target) {
                    return Err(at(i, "E_POINTER"));
                }
                needs_boundaries |=
                    pointer(target, d, line, t[i].col, allow_unresolved_boundaries)?
                        .needs_boundaries;
                targets.push(target.into());
                i += 1;
            }
            for (j, token) in t.iter().enumerate().skip(i) {
                if !token.value.starts_with('~') {
                    return Err(at(j, "E_SYNTAX"));
                }
                expression_tokens(&t[j..j + 1], line, token.col, false)?;
            }

            let reference = group_ref("voice", voice_id);
            self.positions
                .insert(reference.clone(), (line as u32, t[1].col as u32));
            if self.voices.len() == self.voices.capacity() {
                self.voices.reserve_exact(512);
            }
            self.voices.push(Voice {
                id: reference.id,
                primary: role == "primary",
                intent_count: (t.len() - i) as u16,
                members: members.into_boxed_slice(),
                targets: targets.into_boxed_slice(),
                line: line as u32,
                column: t[1].col as u32,
            });
            let mut row = format!("voice {voice_id} {role} {}", quote(name));
            for field in &t[4..] {
                row.push(' ');
                row.push_str(&field.value);
            }
            (3, row)
        } else {
            if self.order.is_some() {
                return Err(at(0, "E_GROUP_ORDER_DUP"));
            }
            let mut order = Vec::new();
            let mut seen = BTreeSet::new();
            let mut i = 1;
            loop {
                let kind = GROUP_KINDS
                    .iter()
                    .copied()
                    .find(|&kind| kind == value(i))
                    .ok_or_else(|| at(i, "E_GROUP_ORDER_REF"))?;
                let group_id = id(i + 1)?;
                if !seen.insert((kind, group_id)) {
                    return Err(at(i, "E_GROUP_ORDER_REF_DUP"));
                }
                order.push(group_ref(kind, group_id));
                i += 2;
                if i == t.len() {
                    break;
                }
            }
            self.order = Some(order);
            (
                5,
                t.iter()
                    .map(|t| t.value.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        };
        Ok((
            Segment {
                rank,
                key: Key {
                    label: empty_label.clone(),
                    word: 0,
                    slice: 0,
                    section: 0,
                },
                units: 0,
                row: row.into(),
            },
            needs_boundaries,
        ))
    }
}

// Iterative traversal accepts deeply nested acts without using the call stack.
// Postorder gives children before parents for transitive styling.
fn membership(data: &VoiceData) -> R<(Vec<Vec<usize>>, Vec<usize>)> {
    let ids: HashMap<_, _> = data
        .voices
        .iter()
        .enumerate()
        .map(|(i, voice)| (voice.id.as_ref(), i))
        .collect();
    let mut missing = None;
    let edges: Vec<Vec<_>> = data
        .voices
        .iter()
        .map(|voice| {
            voice
                .members
                .iter()
                .filter_map(|(id, col)| match ids.get(id.as_ref()) {
                    Some(i) => Some((*i, *col)),
                    None => {
                        missing.get_or_insert(err(
                            "E_VOICE_MEMBER",
                            voice.line as usize,
                            *col as usize,
                        ));
                        None
                    }
                })
                .collect()
        })
        .collect();
    let mut state = vec![0; edges.len()];
    let mut postorder = Vec::new();
    let mut cycle: Option<ParseError> = None;
    for root in 0..edges.len() {
        if state[root] != 0 {
            continue;
        }
        let mut stack = vec![(root, edges[root].iter())];
        state[root] = 1;
        while let Some((node, children)) = stack.last_mut() {
            if let Some(&(child, column)) = children.next() {
                match state[child] {
                    0 => {
                        state[child] = 1;
                        stack.push((child, edges[child].iter()));
                    }
                    1 => {
                        let candidate = err(
                            "E_VOICE_CYCLE",
                            data.voices[*node].line as usize,
                            column as usize,
                        );
                        if cycle
                            .as_ref()
                            .is_none_or(|e| (candidate.line, candidate.column) < (e.line, e.column))
                        {
                            cycle = Some(candidate);
                        }
                    }
                    _ => {}
                }
            } else {
                state[*node] = 2;
                postorder.push(*node);
                stack.pop();
            }
        }
    }
    if let Some(e) = missing
        .into_iter()
        .chain(cycle)
        .min_by_key(|e| (e.line, e.column))
    {
        return Err(e);
    }
    Ok((
        edges
            .into_iter()
            .map(|row| row.into_iter().map(|(i, _)| i).collect())
            .collect(),
        postorder,
    ))
}

fn merge(ranges: &mut Vec<Interval>) {
    ranges.sort_unstable_by_key(|range| (range.start, range.end));
    let mut kept = 0;
    for i in 0..ranges.len() {
        if kept > 0 && ranges[kept - 1].end >= ranges[i].start {
            ranges[kept - 1].end = ranges[kept - 1].end.max(ranges[i].end);
        } else {
            ranges[kept] = ranges[i].clone();
            kept += 1;
        }
    }
    ranges.truncate(kept);
}

fn uncovered(coverage: &[Interval], within: Interval) -> Vec<Interval> {
    let mut rest = Vec::new();
    let mut start = within.start;
    let first = coverage.partition_point(|r| r.end <= start);
    for r in coverage[first..]
        .iter()
        .take_while(|r| r.start < within.end)
    {
        if start < r.start {
            rest.push(start..r.start);
        }
        start = start.max(r.end);
    }
    if start < within.end {
        rest.push(start..within.end);
    }
    rest
}

pub(super) fn validate(
    d: &Document,
    data: &VoiceData,
    resolve_coverage: bool,
) -> R<Vec<ParseError>> {
    if data.positions.is_empty() && data.order.is_none() {
        return Ok(Vec::new());
    }
    let (edges, postorder) = membership(data)?;
    let mut warnings = Vec::new();
    let mut in_primary = vec![false; data.voices.len()];
    for &i in postorder.iter().rev() {
        let v = &data.voices[i];
        if in_primary[i] && v.primary {
            warnings.push(err(
                "W_VOICE_MEMBER_PRIMARY",
                v.line as usize,
                v.column as usize,
            ));
        }
        if in_primary[i] || v.primary {
            for &child in &edges[i] {
                in_primary[child] = true;
            }
        }
    }
    // Membership is independent of segmentation. Coverage and fallback
    // attribution require every voice target's word boundaries.
    if !resolve_coverage {
        return Ok(warnings);
    }
    let analysis = Analysis::new(d, data, &edges, &postorder, false)?;
    for reference in analysis.unpinned() {
        let (line, column) = data.positions[reference];
        warnings.push(err(
            "W_GROUP_ORDER_UNPINNED",
            line as usize,
            column as usize,
        ));
    }
    Ok(warnings)
}

struct Group<'a> {
    reference: GroupRef,
    coverage: Box<Coverage>,
    intents: &'a str,
    whole_lines: Vec<Interval>,
    pinned: bool,
}

struct Analysis<'a> {
    layout: Layout,
    explicit: Vec<Coverage>,
    parallel: Vec<Interval>,
    groups: Vec<Group<'a>>,
    fallback: Option<usize>,
}

// Bounds the expansion of compact spans and membership DAGs during group
// analysis. The payload and physical row limits already bound the graph itself.
const GROUP_WORK_LIMIT: usize = 262_144;

fn spend(work: &mut usize, amount: usize, position: (u32, u32)) -> R<()> {
    *work = work.saturating_add(amount);
    if *work > GROUP_WORK_LIMIT {
        return Err(err(
            "E_GROUP_WORK_LIMIT",
            position.0 as usize,
            position.1 as usize,
        ));
    }
    Ok(())
}

fn name(token: &str) -> &str {
    token.split('(').next().unwrap()
}

fn contains(ranges: &[Interval], point: usize) -> bool {
    let i = ranges.partition_point(|range| range.end <= point);
    ranges.get(i).is_some_and(|range| range.start <= point)
}

fn intersects(ranges: &[Interval], interval: &Interval) -> bool {
    let i = ranges.partition_point(|range| range.end <= interval.start);
    ranges
        .get(i)
        .is_some_and(|range| range.start < interval.end)
}

impl<'a> Analysis<'a> {
    fn new(
        d: &'a Document,
        data: &VoiceData,
        edges: &[Vec<usize>],
        postorder: &[usize],
        keep_explicit: bool,
    ) -> R<Self> {
        let layout = Layout::new(d);
        let explicit: Vec<_> = data
            .voices
            .iter()
            .map(|voice| {
                let mut coverage = Coverage::default();
                for target in &voice.targets {
                    layout.target(d, target, &mut coverage, TextCoverage::Addressed);
                }
                coverage.normalize();
                coverage
            })
            .collect();
        let mut primaries = data.voices.iter().enumerate().filter(|(_, v)| v.primary);
        let fallback = primaries
            .next()
            .map(|(i, _)| i)
            .filter(|_| primaries.next().is_none());
        let segments = ordered_segments(d);
        let voice_count = data.voices.iter().filter(|v| v.intent_count > 0).count();
        let other_count = segments
            .iter()
            .filter(|s| {
                (s.rank == 4 || s.rank == 1 && s.key.section == 0)
                    && s.row.as_bytes().windows(2).any(|b| b == b" ~")
            })
            .count();
        let mut groups = Vec::with_capacity(voice_count + other_count);
        let (explicit, mut styles) = if keep_explicit {
            let styles = explicit.clone();
            (explicit, styles)
        } else {
            (Vec::new(), explicit)
        };
        let mut work = 0;
        if let Some(i) = fallback {
            let mut all = Coverage::default();
            for coverage in &styles {
                all.text.extend(coverage.text.iter().cloned());
                all.lines.extend(coverage.lines.iter().cloned());
            }
            all.normalize();
            styles[i].text.extend(uncovered(&all.text, 0..layout.end));
            for range in uncovered(&all.lines, 0..d.lines.len()) {
                for line in range.filter(|&line| d.lines[line].word_count == 0) {
                    styles[i].lines.push(line..line + 1);
                }
            }
            styles[i].normalize();
        }
        for &i in postorder {
            let voice = &data.voices[i];
            for &child in &edges[i] {
                let coverage = &styles[child];
                spend(
                    &mut work,
                    coverage.text.len() + coverage.lines.len(),
                    (voice.line, voice.column),
                )?;
                let coverage = coverage.clone();
                styles[i].text.extend(coverage.text);
                styles[i].lines.extend(coverage.lines);
            }
            styles[i].normalize();
        }

        let mut parallel = Coverage::default();
        let mut voice_styles = data.voices.iter().zip(styles);
        let mut section_count = 0;
        for segment in segments {
            let (reference, coverage, intents) = match segment.rank {
                3 => {
                    let (voice, coverage) = voice_styles.next().unwrap();
                    if voice.intent_count == 0 {
                        continue;
                    }
                    // Count trailing bare fields to skip the quoted name.
                    let start = segment
                        .row
                        .rmatch_indices(' ')
                        .nth(usize::from(voice.intent_count) - 1)
                        .unwrap()
                        .0
                        + 1;
                    let intents = &segment.row[start..];
                    (
                        GroupRef {
                            kind: "voice",
                            id: voice.id.clone(),
                        },
                        coverage,
                        intents,
                    )
                }
                1 | 4 => {
                    let mut fields = segment.row.split(' ');
                    let first = fields.next().unwrap();
                    if segment.rank == 1 {
                        if fields.any(|t| matches!(name(t), "+adlib" | "+backing")) {
                            layout.target(d, first, &mut parallel, TextCoverage::WholeWords);
                        }
                        let Some(start) = segment.row.find(" ~") else {
                            continue;
                        };
                        if !d.section_indices.contains_key(first) {
                            continue;
                        }
                        let mut coverage = Coverage::default();
                        layout.target(d, first, &mut coverage, TextCoverage::Addressed);
                        (
                            group_ref("section", first),
                            coverage,
                            &segment.row[start + 1..],
                        )
                    } else {
                        let id = fields.next().unwrap();
                        let Some(start) = segment.row.find(" ~") else {
                            continue;
                        };
                        let intents = &segment.row[start + 1..];
                        let mode = if intents.split(' ').any(|t| name(t) == "~justify") {
                            TextCoverage::StageWithJustify
                        } else {
                            TextCoverage::Addressed
                        };
                        let mut coverage = Coverage::default();
                        for field in fields.take_while(|t| !t.starts_with('~')) {
                            layout.target(d, field, &mut coverage, mode);
                        }
                        coverage.normalize();
                        (group_ref("stage", id), coverage, intents)
                    }
                }
                _ => continue,
            };
            let group = Group {
                reference,
                coverage: Box::new(coverage),
                intents,
                whole_lines: Vec::new(),
                pinned: false,
            };
            section_count += usize::from(segment.rank == 1);
            groups.push(group);
        }
        drop(voice_styles);
        parallel.normalize();
        // The segment comparator puts sections before voices, both in
        // their own order. Styling applies voices before sections.
        groups[..section_count + voice_count].rotate_left(section_count);
        let order: HashMap<_, _> = data
            .order
            .iter()
            .flatten()
            .enumerate()
            .map(|(i, r)| (r, i))
            .collect();
        if !order.is_empty() {
            for group in &mut groups {
                group.pinned = order.contains_key(&group.reference);
            }
            groups.sort_by_key(|g| order.get(&g.reference).map_or(0, |i| i + 1));
        }

        let lead = uncovered(&parallel.text, 0..layout.end);
        for group in &mut groups {
            if !group.intents.split(' ').any(|t| name(t) == "~justify") {
                continue;
            }
            let position = data.positions[&group.reference];
            let coarse = if group.reference.kind == "stage" {
                &group.coverage.coarse_text
            } else {
                &group.coverage.text
            };
            let mut candidates = group.coverage.lines.clone();
            for range in coarse {
                let start = layout
                    .words
                    .partition_point(|words| *words.last().unwrap() <= range.start);
                let end = layout.words.partition_point(|words| words[0] < range.end);
                candidates.push(start..end);
            }
            merge(&mut candidates);
            for i in candidates.into_iter().flatten() {
                let offsets = &layout.words[i];
                spend(&mut work, 1, position)?;
                let line = offsets[0]..*offsets.last().unwrap();
                let applies = if line.is_empty() {
                    contains(&group.coverage.lines, i)
                } else if !intersects(&lead, &line) {
                    contains(&group.coverage.lines, i) || intersects(coarse, &line)
                } else {
                    covers_lead(coarse, &lead, line, &mut work, position)?
                };
                if applies {
                    if let Some(last) = group.whole_lines.last_mut().filter(|r| r.end == i) {
                        last.end += 1;
                    } else {
                        group.whole_lines.push(i..i + 1);
                    }
                }
            }
        }
        for group in &groups {
            let names: BTreeSet<_> = group.intents.split(' ').map(name).collect();
            let general = names.len() - usize::from(names.contains("~justify"));
            spend(
                &mut work,
                group.whole_lines.len()
                    + general * (group.coverage.text.len() + group.coverage.lines.len()),
                data.positions[&group.reference],
            )?;
        }
        Ok(Self {
            layout,
            explicit,
            parallel: parallel.text,
            groups,
            fallback,
        })
    }

    fn unpinned(&self) -> impl Iterator<Item = &GroupRef> {
        // Text slots, line indices, and group indices are bounded by payload bytes.
        type GroupInterval = (u32, u32, u32);
        let mut lanes: BTreeMap<(&str, bool), Vec<GroupInterval>> = BTreeMap::new();
        for (i, group) in self.groups.iter().enumerate() {
            let names: BTreeSet<_> = group.intents.split(' ').map(name).collect();
            for intent in names {
                let ranges: &[(&[Interval], bool)] = if intent == "~justify" {
                    &[(&group.whole_lines, true)]
                } else {
                    &[(&group.coverage.text, false), (&group.coverage.lines, true)]
                };
                for &(ranges, line_grain) in ranges {
                    lanes.entry((intent, line_grain)).or_default().extend(
                        ranges
                            .iter()
                            .map(|r| (r.start as u32, r.end as u32, i as u32)),
                    );
                }
            }
        }
        let mut conflicts = vec![false; self.groups.len()];
        for intervals in lanes.values_mut() {
            intervals.sort_unstable();
            let mut greatest_end = 0;
            for (offset, &(start, end, i)) in intervals.iter().enumerate() {
                // The ranges of any one group are disjoint. An overlap with
                // an earlier interval or the next start means another group.
                if !self.groups[i as usize].pinned
                    && (start < greatest_end
                        || intervals.get(offset + 1).is_some_and(|next| next.0 < end))
                {
                    conflicts[i as usize] = true;
                }
                greatest_end = greatest_end.max(end);
            }
        }
        self.groups
            .iter()
            .zip(conflicts)
            .filter(|(_, conflict)| *conflict)
            .map(|(group, _)| &group.reference)
    }
}

fn covers_lead(
    coverage: &[Interval],
    lead: &[Interval],
    line: Interval,
    work: &mut usize,
    position: (u32, u32),
) -> R<bool> {
    let first = lead.partition_point(|r| r.end <= line.start);
    for r in lead[first..].iter().take_while(|r| r.start < line.end) {
        spend(work, 1, position)?;
        let start = r.start.max(line.start);
        let end = r.end.min(line.end);
        let i = coverage.partition_point(|c| c.end <= start);
        if !coverage
            .get(i)
            .is_some_and(|c| c.start <= start && end <= c.end)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

use super::json::{jq, row_json};
use std::fmt::Write;

pub(super) struct View<'a> {
    pub(super) role_voices: Vec<Option<usize>>,
    line_justify: Vec<Option<&'a str>>,
    analysis: Analysis<'a>,
}

fn sole_owners(coverage: impl Iterator<Item = (usize, Interval)>) -> Vec<(Interval, usize)> {
    let mut events = Vec::new();
    for (id, range) in coverage {
        events.push((range.start, id));
        events.push((range.end, id));
    }
    events.sort_unstable();
    let mut owners = Vec::new();
    let mut active = BTreeSet::new();
    let mut previous = 0;
    for (point, id) in events {
        if previous < point && active.len() == 1 {
            let owner = *active.first().unwrap();
            if let Some((range, _)) = owners
                .last_mut()
                .filter(|(range, i): &&mut (Interval, usize)| range.end == previous && *i == owner)
            {
                range.end = point;
            } else {
                owners.push((previous..point, owner));
            }
        }
        if !active.remove(&id) {
            active.insert(id);
        }
        previous = point;
    }
    owners
}

impl<'a> View<'a> {
    pub(super) fn new(d: &'a Document, data: &VoiceData) -> Self {
        let (edges, postorder) = membership(data).expect("validated membership");
        let analysis =
            Analysis::new(d, data, &edges, &postorder, true).expect("validated group work");
        let explicit_text = sole_owners(
            analysis
                .explicit
                .iter()
                .enumerate()
                .flat_map(|(i, c)| c.text.iter().cloned().map(move |r| (i, r))),
        );
        let explicit_lines = sole_owners(
            analysis
                .explicit
                .iter()
                .enumerate()
                .flat_map(|(i, c)| c.lines.iter().cloned().map(move |r| (i, r))),
        );
        let lead = uncovered(&analysis.parallel, 0..analysis.layout.end);
        let mut role_voices = Vec::new();
        for (line, offsets) in analysis.layout.words.iter().enumerate() {
            let text = offsets[0]..*offsets.last().unwrap();
            let mut units = lead[lead.partition_point(|range| range.end <= text.start)..]
                .iter()
                .take_while(|range| range.start < text.end)
                .map(|range| range.start.max(text.start)..range.end.min(text.end));
            let owner_of = |owners: &[(Interval, usize)], target: Interval| {
                let i = owners.partition_point(|(r, _)| r.end <= target.start);
                owners
                    .get(i)
                    .filter(|(r, _)| r.start <= target.start && target.end <= r.end)
                    .map(|(_, i)| *i)
            };
            let voice = match units.next().filter(|_| !text.is_empty()) {
                Some(first) => owner_of(&explicit_text, first)
                    .filter(|&i| units.all(|unit| owner_of(&explicit_text, unit) == Some(i))),
                None => owner_of(&explicit_lines, line..line + 1),
            };
            role_voices.push(voice);
        }

        // Resolve whole-line group intent by rank, then the exact line's expr.
        let mut line_justify = vec![None; d.lines.len()];
        for group in &analysis.groups {
            if let Some(token) = group.intents.rsplit(' ').find(|t| name(t) == "~justify") {
                for range in &group.whole_lines {
                    line_justify[range.clone()].fill(Some(token));
                }
            }
        }
        for segment in ordered_segments(d).into_iter().filter(|s| s.rank == 1) {
            let mut fields = segment.row.split(' ');
            if let Some(&i) = d.line_indices.get(fields.next().unwrap()) {
                if let Some(token) = fields.find(|t| name(t) == "~justify") {
                    line_justify[i] = Some(token);
                }
            }
        }
        Self {
            role_voices,
            line_justify,
            analysis,
        }
    }

    fn voice_id<'b>(&self, data: &'b VoiceData, index: usize) -> &'b str {
        &data.voices[index].id
    }

    pub(super) fn write(&self, d: &Document, data: &VoiceData, out: &mut String) {
        let ordered = ordered_segments(d);
        let voices = ordered
            .iter()
            .filter(|s| s.rank == 3)
            .map(|s| row_json(&s.row))
            .collect::<Vec<_>>()
            .join(",");
        write!(out, ",\"voices\":[{voices}]").unwrap();
        if let Some(row) = ordered.iter().find(|s| s.rank == 5) {
            write!(out, ",\"groupOrder\":{}", row_json(&row.row)).unwrap();
        }
        write_call_responses(&ordered, out);
        if let Some(i) = self.analysis.fallback {
            write!(out, ",\"fallbackVoice\":{}", jq(self.voice_id(data, i))).unwrap();
        }
        out.push_str(",\"voiceCredits\":[");
        for (i, coverage) in self.analysis.explicit.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write!(out, "{{\"id\":{},\"text\":", jq(self.voice_id(data, i))).unwrap();
            write_ranges(out, &coverage.text);
            out.push_str(",\"lines\":");
            write_ranges(out, &coverage.lines);
            out.push('}');
        }
        out.push_str("],\"styleGroups\":[");
        for (i, group) in self.analysis.groups.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write!(
                out,
                "{{\"kind\":{},\"id\":{},\"intents\":[",
                jq(group.reference.kind),
                jq(&group.reference.id)
            )
            .unwrap();
            for (j, token) in group.intents.split(' ').enumerate() {
                if j > 0 {
                    out.push(',');
                }
                out.push_str(&jq(token));
            }
            out.push_str("],\"text\":");
            write_ranges(out, &group.coverage.text);
            out.push_str(",\"lines\":");
            write_ranges(out, &group.coverage.lines);
            out.push_str(",\"wholeLines\":");
            write_ranges(out, &group.whole_lines);
            out.push('}');
        }
        out.push_str("],\"lineJustify\":[");
        let mut by_token: BTreeMap<&str, Vec<Interval>> = BTreeMap::new();
        for (line, token) in self.line_justify.iter().enumerate() {
            let Some(token) = token else {
                continue;
            };
            let ranges = by_token.entry(token).or_default();
            if let Some(last) = ranges.last_mut().filter(|r| r.end == line) {
                last.end += 1;
            } else {
                ranges.push(line..line + 1);
            }
        }
        for (i, (token, lines)) in by_token.into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write!(out, "{{\"token\":{},\"lines\":", jq(token)).unwrap();
            write_ranges(out, &lines);
            out.push('}');
        }
        out.push_str("],\"localIntents\":[");
        let mut comma = false;
        for segment in ordered.iter().filter(|s| s.rank == 1) {
            let mut fields = segment.row.split(' ');
            let target = fields.next().unwrap();
            if d.section_indices.contains_key(target) {
                continue;
            }
            let tokens = fields
                .filter(|t| t.starts_with('~'))
                .map(jq)
                .collect::<Vec<_>>();
            if tokens.is_empty() {
                continue;
            }
            if comma {
                out.push(',');
            }
            comma = true;
            write!(
                out,
                "{{\"target\":{},\"tokens\":[{}]}}",
                jq(target),
                tokens.join(",")
            )
            .unwrap();
        }
        out.push(']');
    }
}

pub(super) fn is_call_response(segment: &Segment) -> bool {
    segment.rank == 2 && segment.row.starts_with("rel call-response ")
}

pub(super) fn write_call_responses(segments: &[&Segment], out: &mut String) {
    let calls = segments
        .iter()
        .filter(|s| is_call_response(s))
        .map(|s| row_json(&s.row))
        .collect::<Vec<_>>()
        .join(",");
    write!(out, ",\"callResponses\":[{calls}]").unwrap();
}

fn write_ranges(out: &mut String, ranges: &[Interval]) {
    out.push('[');
    for (i, range) in ranges.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write!(out, "[{},{}]", range.start, range.end).unwrap();
    }
    out.push(']');
}
