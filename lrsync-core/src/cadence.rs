//! Integer cadence projection of validated tempo rows and sync bindings.
use super::{err, json::jq, visit_sync_bindings, Document, R};
use std::{cmp::Reverse, fmt, fmt::Write};

const STEP_NUMERATOR: i64 = 60_000_000;
pub const DEFAULT_DIVISION: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Lead,
    Parallel,
}

impl fmt::Display for Layer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Lead => "lead",
            Self::Parallel => "parallel",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CadenceRow {
    pub pointer: String,
    pub layer: Layer,
    pub bar: i64,
    pub step: i64,
    pub offset: i64,
}

impl fmt::Display for CadenceRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}\t{}\t{}\t{}\t{}",
            self.pointer, self.layer, self.bar, self.step, self.offset
        )
    }
}

struct GridSegment {
    anchor: i64,
    denominator: i64,
    steps_per_bar: i64,
    first_bar: i64,
    first_step: i64,
    last_step: i64,
}

fn round_half_up(numerator: i64, denominator: i64) -> i64 {
    (2 * numerator + denominator).div_euclid(2 * denominator)
}

impl GridSegment {
    fn time(&self, step: i64) -> i64 {
        self.anchor + round_half_up(step * STEP_NUMERATOR, self.denominator)
    }

    fn nearest(&self, start: i64) -> (i64, i64) {
        let floor = ((start - self.anchor) * self.denominator).div_euclid(STEP_NUMERATOR);
        [floor, floor + 1]
            .map(|step| {
                let step = step.clamp(self.first_step, self.last_step);
                (step, self.time(step))
            })
            .into_iter()
            .min_by_key(|&(_, time)| ((start - time).abs(), Reverse(time)))
            .unwrap()
    }
}

/// Query every bound word or slice. None indicates that the file has no tempo map.
pub fn cadence(document: &Document, division: u8) -> R<Option<Vec<CadenceRow>>> {
    if !matches!(division, 1 | 2 | 3 | 4 | 6 | 8 | 12) {
        return Err(err("E_CADENCE_DIVISION", 1, 1));
    }
    if document.tempos.is_empty() {
        return Ok(None);
    }

    let mut tempos = document.tempos.iter().peekable();
    let mut grid = Vec::with_capacity(tempos.len());
    let mut first_bar = 1;
    while let Some((&anchor, tempo)) = tempos.next() {
        let numerator = tempo.beats * 4 * i64::from(division);
        if numerator % tempo.unit != 0 {
            return Err(err("E_CADENCE_METER", tempo.line, tempo.meter_column));
        }
        let steps_per_bar = numerator / tempo.unit;
        let denominator = tempo.milli_bpm * i64::from(division);
        let anchor = i64::from(anchor);
        let mut segment = GridSegment {
            anchor,
            denominator,
            steps_per_bar,
            first_bar,
            first_step: if grid.is_empty() { i64::MIN } else { 0 },
            last_step: i64::MAX,
        };
        if let Some((&next, _)) = tempos.peek() {
            let length = i64::from(next) - anchor;
            let bars = round_half_up(length * denominator, steps_per_bar * STEP_NUMERATOR).max(1);
            // For a rounded time strictly before the next anchor, the exact
            // offset must be strictly less than length minus half a millisecond.
            let last_step_before_next = ((2 * length - 1) * denominator - 1) / (2 * STEP_NUMERATOR);
            segment.last_step = (bars * steps_per_bar - 1).min(last_step_before_next);
            first_bar += bars;
        }
        grid.push(segment);
    }

    let mut rows = Vec::new();
    visit_sync_bindings(document, |binding| {
        let line = &document.lines[binding.line_index];
        let start = i64::from(binding.start);
        let index = grid
            .partition_point(|segment| segment.anchor <= start)
            .saturating_sub(1);
        let segment = &grid[index];
        let (step, time) = segment.nearest(start);
        // Earlier steps precede this segment's anchor. Of the later segments,
        // only the next anchor can be nearest.
        let (segment, step, time) = match grid.get(index + 1) {
            Some(next) if next.anchor - start <= (start - time).abs() => (next, 0, next.anchor),
            _ => (segment, step, time),
        };
        rows.push((
            start,
            CadenceRow {
                pointer: format!("{}.{}", line.label, binding.target),
                layer: if binding.parallel {
                    Layer::Parallel
                } else {
                    Layer::Lead
                },
                bar: segment.first_bar + step.div_euclid(segment.steps_per_bar),
                step: step.rem_euclid(segment.steps_per_bar) + 1,
                offset: start - time,
            },
        ));
    });
    rows.sort_unstable_by(|(a_start, a), (b_start, b)| {
        a_start.cmp(b_start).then_with(|| {
            let a = a.pointer[1..].split('.');
            let b = b.pointer[1..].split('.');
            a.map(|part| (part.len(), part))
                .cmp(b.map(|part| (part.len(), part)))
        })
    });
    Ok(Some(rows.into_iter().map(|(_, row)| row).collect()))
}

/// Serialize the derived query result for the CLI and browser.
pub fn cadence_json(rows: Option<&[CadenceRow]>) -> String {
    let mut json = format!(r#"{{"hasTempoMap":{},"rows":["#, rows.is_some());
    for (index, row) in rows.unwrap_or_default().iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        write!(
            json,
            r#"{{"pointer":{},"layer":"{}","bar":{},"step":{},"offset":{}}}"#,
            jq(&row.pointer),
            row.layer,
            row.bar,
            row.step,
            row.offset
        )
        .unwrap();
    }
    json.push_str("]}");
    json
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        static OUTPUT: RefCell<String> = const { RefCell::new(String::new()) };
    }

    #[no_mangle]
    pub extern "C" fn lrsync_cadence_input(len: usize) -> *mut u8 {
        INPUT.with_borrow_mut(|input| {
            if len > 1_048_576 {
                input.clear();
                return std::ptr::null_mut();
            }
            input.resize(len, 0);
            input.as_mut_ptr()
        })
    }

    #[no_mangle]
    pub extern "C" fn lrsync_cadence_run(division: u32) -> usize {
        let result = INPUT.with_borrow(|input| {
            let document = crate::parse_bytes(input)?;
            cadence(&document, u8::try_from(division).unwrap_or(0))
        });
        OUTPUT.with_borrow_mut(|output| {
            *output = match result {
                Ok(rows) => cadence_json(rows.as_deref()),
                Err(e) => format!(
                    r#"{{"error":"{}","line":{},"column":{}}}"#,
                    e.code, e.line, e.column
                ),
            };
            output.len()
        })
    }

    #[no_mangle]
    pub extern "C" fn lrsync_cadence_output() -> *const u8 {
        OUTPUT.with_borrow(|output| output.as_ptr())
    }
}
