//! Raw wasm API. Prepare an input, write its UTF-8 bytes, run once, and copy the
//! result before the next run. Recreate views of memory after allocating calls.
//!
//! Operation IDs are 0 validate, 1 canonicalize, 2 to-json, 3 from-json,
//! 4 words, 5 cadence, 6 retime, 7 edit, 8 from-lyrics, and 9 retime-many. See spec §18 for the run option
//! and request framing. DSL is limited to 1 MiB and JSON input to 64 MiB.
//!
//! All output is UTF-8 JSON. Success has ok:true and warnings. The value is a
//! string for canonicalize, to-json, from-json, retime, retime-many, edit and from-lyrics, an object for
//! words and cadence, and omitted for validate. Failure has ok:false, error,
//! and warnings.
//! Each diagnostic has code, line, and column, and may have a message.
//! W_EDIT_DROPPED also identifies the dropped kind and pointer.
//! W_FORWARD_CONTENT at 1:1 denotes preserved future-version content.
//! Strict mode promotes the first warning to the error and retains the full
//! warning list.
use super::*;
use std::{cell::RefCell, fmt::Write, ptr};

const VALIDATE: u32 = 0;
const CANONICALIZE: u32 = 1;
const TO_JSON: u32 = 2;
const FROM_JSON: u32 = 3;
const WORDS: u32 = 4;
const CADENCE: u32 = 5;
const RETIME: u32 = 6;
const EDIT: u32 = 7;
const FROM_LYRICS: u32 = 8;
const RETIME_MANY: u32 = 9;
const DSL_LIMIT: usize = 1_048_576;
const RETIME_HEADER_LIMIT: usize = 16_384 + 32;
const RETIME_MANY_HEADER_LIMIT: usize = DSL_LIMIT;
// Line pointer and decoded text, plus a decimal byte count and two LFs.
const EDIT_HEADER_LIMIT: usize = 2 * PHYSICAL_LINE_LIMIT + 7;
const TITLE_LIMIT: usize = 16_384;
const CADENCE_STRICT: u32 = 1 << 31;

thread_local! {
    static INPUT: RefCell<R<(u32, Vec<u8>)>> = const { RefCell::new(Err(no_input())) };
    static OUTPUT: RefCell<String> = const { RefCell::new(String::new()) };
}

const fn no_input() -> ParseError {
    err("E_WASM_INPUT", 1, 1)
}

#[no_mangle]
pub extern "C" fn lrsync_input(operation: u32, len: usize) -> *mut u8 {
    let prepared = if operation > RETIME_MANY {
        Err(err("E_WASM_OPERATION", 1, 1))
    } else {
        let limit = match operation {
            FROM_JSON => 64 * DSL_LIMIT,
            RETIME => DSL_LIMIT + RETIME_HEADER_LIMIT,
            RETIME_MANY => DSL_LIMIT + RETIME_MANY_HEADER_LIMIT,
            EDIT => DSL_LIMIT + EDIT_HEADER_LIMIT,
            FROM_LYRICS => DSL_LIMIT + TITLE_LIMIT,
            _ => DSL_LIMIT,
        };
        if len > limit {
            Err(err("E_PAYLOAD_LIMIT", 1, 1))
        } else {
            Ok((operation, vec![0; len]))
        }
    };
    INPUT.with_borrow_mut(|input| {
        *input = prepared;
        match input {
            Ok((_, bytes)) => bytes.as_mut_ptr(),
            Err(_) => ptr::null_mut(),
        }
    })
}

#[no_mangle]
pub extern "C" fn lrsync_run(option: u32) -> usize {
    let mut warnings = Vec::new();
    let result = INPUT
        .with(|input| input.replace(Err(no_input())))
        .and_then(|(operation, input)| run(operation, option, &input, &mut warnings));
    OUTPUT.with_borrow_mut(|output| {
        output.clear();
        match &result {
            Ok(_) => output.push_str("{\"ok\":true"),
            Err(error) => {
                output.push_str("{\"ok\":false,\"error\":");
                diagnostic(output, error);
            }
        }
        output.push_str(",\"warnings\":[");
        for (index, warning) in warnings.iter().enumerate() {
            if index > 0 {
                output.push(',');
            }
            diagnostic(output, warning);
        }
        output.push(']');
        if let Ok(Some(value)) = result {
            output.push_str(",\"value\":");
            output.push_str(&value);
        }
        output.push('}');
        output.len()
    })
}

#[no_mangle]
pub extern "C" fn lrsync_output() -> *const u8 {
    OUTPUT.with_borrow(|output| output.as_ptr())
}

fn diagnostic(out: &mut String, e: &ParseError) {
    write!(
        out,
        r#"{{"code":"{}","line":{},"column":{}"#,
        e.code, e.line, e.column
    )
    .unwrap();
    if let Some(c) = e.scalar() {
        write!(out, r#","scalar":"U+{:04X}""#, c as u32).unwrap();
    }
    if let Some(message) = &e.message {
        write!(out, r#","message":{}"#, json::jq(message)).unwrap();
    }
    if let Some(item) = e.dropped() {
        write!(
            out,
            r#","dropped":{{"kind":"{}","pointer":{}}}"#,
            item.kind,
            json::jq(&item.pointer)
        )
        .unwrap();
    }
    out.push('}');
}

fn run(
    operation: u32,
    option: u32,
    input: &[u8],
    warnings: &mut Vec<ParseError>,
) -> R<Option<String>> {
    if operation == FROM_LYRICS {
        let (title_bytes, lyric) = input
            .split_at_checked(option.saturating_sub(1) as usize)
            .ok_or_else(no_input)?;
        if lyric.len() > DSL_LIMIT {
            return Err(err("E_PAYLOAD_LIMIT", 1, 1));
        }
        if title_bytes.len() > TITLE_LIMIT {
            return Err(err("E_PHYSICAL_LINE_LIMIT", 1, 1));
        }
        let title = if option == 0 {
            None
        } else {
            Some(std::str::from_utf8(title_bytes).map_err(|e| utf8_fault(title_bytes, e))?)
        };
        return from_lyrics_bytes(lyric, title).map(|source| Some(json::jq(&source)));
    }
    let (document, edited_source) = match operation {
        FROM_JSON => {
            let text = std::str::from_utf8(input).map_err(|error| utf8_fault(input, error))?;
            (from_json_projection(text).map_err(|e| e.0)?, None)
        }
        RETIME => {
            let (source, document) = run_retime(input, option)?;
            (document, Some(source))
        }
        RETIME_MANY => {
            let (source, document) = run_retime_many(input)?;
            (document, Some(source))
        }
        EDIT => {
            let (source, document) = run_edit(input)?;
            (document, Some(source))
        }
        _ => (parse_bytes(input)?, None),
    };
    warnings.extend_from_slice(document.warnings());
    let strict_bit = if operation == CADENCE {
        CADENCE_STRICT
    } else {
        1
    };
    if option & strict_bit != 0 {
        if let Some(warning) = warnings.first() {
            return Err(warning.clone());
        }
    }
    match operation {
        VALIDATE => Ok(None),
        CANONICALIZE | FROM_JSON => Ok(Some(json::jq(&canonicalize(&document)))),
        RETIME | RETIME_MANY | EDIT => Ok(Some(json::jq(&edited_source.expect("edited source")))),
        TO_JSON => Ok(Some(json::jq(
            &to_json_projection(&document).map_err(|e| e.0)?,
        ))),
        WORDS => Ok(Some(words(&document))),
        CADENCE => {
            let rows = cadence(
                &document,
                u8::try_from(option & !CADENCE_STRICT).unwrap_or(0),
            )?;
            Ok(Some(cadence_json(rows.as_deref())))
        }
        _ => unreachable!("checked when preparing input"),
    }
}

fn parse_retime_fields<'a>(
    flags: u32,
    pointer: &'a [u8],
    timing: &'a [u8],
    confidence: &'a [u8],
) -> R<RetimeChange<'a>> {
    if flags & !30 != 0 {
        return Err(err("E_RETIME_OPTIONS", 1, 1));
    }
    let pointer = std::str::from_utf8(pointer).map_err(|_| err("E_POINTER", 1, 1))?;
    let timing = std::str::from_utf8(timing).map_err(|_| err("E_TIME", 1, 1))?;
    let confidence = match (flags & 8 != 0, confidence.is_empty()) {
        (true, _) => Some(std::str::from_utf8(confidence).map_err(|_| err("E_NUMBER", 1, 1))?),
        (false, true) => None,
        (false, false) => return Err(no_input()),
    };
    let kept = match flags & 6 {
        0 => None,
        2 => Some(true),
        4 => Some(false),
        _ => return Err(err("E_RETIME_OPTIONS", 1, 1)),
    };
    Ok(RetimeChange {
        pointer,
        timing,
        options: RetimeOptions {
            kept,
            confidence,
            grow_line: flags & 16 != 0,
        },
    })
}

fn run_retime(input: &[u8], option: u32) -> R<(String, Document)> {
    let mut fields = input.splitn(4, |&b| b == b'\n');
    let pointer = fields.next().unwrap();
    let timing = fields.next().ok_or_else(no_input)?;
    let confidence = fields.next().ok_or_else(no_input)?;
    let dsl = fields.next().ok_or_else(no_input)?;
    if input.len() - dsl.len() > RETIME_HEADER_LIMIT || dsl.len() > DSL_LIMIT {
        return Err(err("E_PAYLOAD_LIMIT", 1, 1));
    }
    let change = parse_retime_fields(option & !1, pointer, timing, confidence)?;
    retime(dsl, change.pointer, change.timing, change.options)
}

fn next_lf<'a>(rest: &mut &'a [u8]) -> R<&'a [u8]> {
    let pos = rest.iter().position(|&b| b == b'\n').ok_or_else(no_input)?;
    let field = &rest[..pos];
    *rest = &rest[pos + 1..];
    Ok(field)
}

fn run_retime_many(input: &[u8]) -> R<(String, Document)> {
    let mut rest = input;
    let count_raw = next_lf(&mut rest)?;
    let count = std::str::from_utf8(count_raw)
        .ok()
        .filter(|s| unsigned(s))
        .and_then(|s| s.parse::<usize>().ok())
        .ok_or_else(no_input)?;
    let mut changes = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        let flags_raw = next_lf(&mut rest)?;
        let flags = std::str::from_utf8(flags_raw)
            .ok()
            .filter(|s| unsigned(s))
            .and_then(|s| s.parse::<u32>().ok())
            .ok_or_else(no_input)?;
        let pointer = next_lf(&mut rest)?;
        let timing = next_lf(&mut rest)?;
        let confidence = next_lf(&mut rest)?;
        if input.len() - rest.len() > RETIME_MANY_HEADER_LIMIT {
            return Err(err("E_PAYLOAD_LIMIT", 1, 1));
        }
        changes.push(parse_retime_fields(flags, pointer, timing, confidence)?);
    }
    if input.len() - rest.len() > RETIME_MANY_HEADER_LIMIT || rest.len() > DSL_LIMIT {
        return Err(err("E_PAYLOAD_LIMIT", 1, 1));
    }
    retime_many(rest, &changes)
}

fn run_edit(input: &[u8]) -> R<(String, Document)> {
    let mut fields = input.splitn(3, |&b| b == b'\n');
    let line = fields.next().unwrap();
    let length = fields.next().ok_or_else(no_input)?;
    let rest = fields.next().ok_or_else(no_input)?;
    if line.len() > PHYSICAL_LINE_LIMIT || length.len() > 5 {
        return Err(err("E_PAYLOAD_LIMIT", 1, 1));
    }
    let length = std::str::from_utf8(length)
        .ok()
        .filter(|length| unsigned(length))
        .and_then(|length| length.parse::<usize>().ok())
        .ok_or_else(no_input)?;
    if length > PHYSICAL_LINE_LIMIT {
        return Err(err("E_PAYLOAD_LIMIT", 1, 1));
    }
    let (text, dsl) = rest.split_at_checked(length).ok_or_else(no_input)?;
    if dsl.len() > DSL_LIMIT {
        return Err(err("E_PAYLOAD_LIMIT", 1, 1));
    }
    let line = std::str::from_utf8(line).map_err(|_| err("E_POINTER", 1, 1))?;
    let text = std::str::from_utf8(text).map_err(|_| err("E_EDIT_TEXT", 1, 1))?;
    edit(dsl, line, text)
}
