use super::{
    canonicalize, err, forbidden, parse, quote, untimed_row, utf8_fault, Detail, ParseError, R,
};
use std::fmt::Write;

/// Make a canonical, untimed document from LF-separated artist-authored lyric rows.
/// Diagnostics use input row numbers, including blank rows.
pub fn from_lyrics(text: &str, title: Option<&str>) -> R<String> {
    if text.len() > 1_048_576 {
        return Err(err("E_PAYLOAD_LIMIT", 1, 1));
    }
    let mut source = String::from("lrsync v1\n");
    let mut input_rows = vec![1];
    if let Some(title) = title {
        if title.len() > 16_384 {
            return Err(err("E_PHYSICAL_LINE_LIMIT", 1, 1));
        }
        check_scalars(title, 1, true)?;
        writeln!(source, "meta title {}", quote(title)).unwrap();
        input_rows.push(1);
    }

    let mut new_stanza = true;
    let mut section = 0;
    let mut label = 0;
    for (i, row) in text.split('\n').enumerate() {
        let row_number = i + 1;
        if row.is_empty() {
            new_stanza = true;
            continue;
        }
        check_scalars(row, row_number, false)?;
        if row.bytes().all(|b| b == b' ') {
            return Err(err("E_LYRIC_ROW", row_number, 1));
        }
        if new_stanza {
            section += 1;
            writeln!(source, "section s{section}").unwrap();
            input_rows.push(row_number);
            new_stanza = false;
        }
        label += 1;
        writeln!(source, "{}", untimed_row(&format!("l{label}"), row)).unwrap();
        input_rows.push(row_number);
        if source.len() > 1_048_576 {
            return Err(err("E_PAYLOAD_LIMIT", row_number, 1));
        }
    }
    if label == 0 {
        return Err(err("E_LYRIC_EMPTY", 1, 1));
    }

    // The parser inserts `meta words` and applies the same limits as other doors.
    let document = parse(&source).map_err(|e| err(e.code, input_rows[e.line - 1], 1))?;
    Ok(canonicalize(&document))
}

/// Byte entry for lyric import, with an input position on invalid UTF-8.
pub fn from_lyrics_bytes(input: &[u8], title: Option<&str>) -> R<String> {
    let text = std::str::from_utf8(input).map_err(|e| utf8_fault(input, e))?;
    from_lyrics(text, title)
}

fn check_scalars(text: &str, row: usize, allow_lf: bool) -> R<()> {
    for (i, c) in text.chars().enumerate() {
        let code = if c == '\r' {
            "E_LINE_ENDING"
        } else if forbidden(c) && !(allow_lf && c == '\n') {
            "E_CONTROL"
        } else {
            continue;
        };
        return Err(ParseError {
            detail: Some(Box::new(Detail::Scalar(c))),
            ..err(code, row, i + 1)
        });
    }
    Ok(())
}
