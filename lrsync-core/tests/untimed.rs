use lrsync_core::{
    cadence, canonicalize, edit, from_json_projection, from_lyrics, parse, retime,
    to_json_projection, validate, words, RetimeOptions,
};
use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Stdio},
};

const UNTIMED: &str = "lrsync v1\nmeta words \"2\"\nsection s1\nl1 \"ziv\"\nl2 \"mep\"\n";

macro_rules! row_error {
    ($name:ident, $row:expr, $diagnostic:literal) => {
        #[test]
        fn $name() {
            let input = format!("lrsync v1\nsection s1\n{}\n", $row);
            assert_eq!(validate(&input).unwrap_err().to_string(), $diagnostic);
        }
    };
}

row_error!(
    untimed_profile,
    r#"l1 "ziv" @normal"#,
    "E_BODY_TOKEN at 3:10"
);
row_error!(untimed_mode, r#"l1 "ziv" +mep"#, "E_BODY_TOKEN at 3:10");
row_error!(untimed_intent, r#"l1 "ziv" ~mep"#, "E_BODY_TOKEN at 3:10");
row_error!(
    untimed_newline_first,
    r#"l1 "ziv\n" .9"#,
    "E_LYRIC_NEWLINE at 3:4"
);
row_error!(untimed_fused_marker, r#"l1 ="zib""#, "E_TIME at 3:5");
row_error!(untimed_fused_empty, r#"l1 ="""#, "E_TIME at 3:5");
row_error!(
    untimed_fused_confidence,
    r#"l1 ="zib" .50"#,
    "E_TIME at 3:5"
);
row_error!(
    untimed_confidence_in_range_slot,
    r#"l1 .50 "zib""#,
    "E_TIME at 3:4"
);
row_error!(untimed_bare_marker, r#"l1 = "zib""#, "E_SYNTAX at 3:4");
row_error!(
    untimed_trailing_confidence,
    r#"l1 "ziv" .9"#,
    "E_SYNTAX at 3:10"
);
row_error!(
    untimed_quoted_sigil,
    r#"l1 "ziv" "@normal""#,
    "E_SYNTAX at 3:10"
);
row_error!(
    untimed_many_extras,
    r#"l1 "ziv" .9 = +mep"#,
    "E_SYNTAX at 3:10"
);
row_error!(
    untimed_trailing_quote,
    r#"l1 "ziv" @normal "mep""#,
    "E_BODY_TOKEN at 3:10"
);
row_error!(
    untimed_label_first,
    r#"l01 "ziv" .9 "mep""#,
    "E_LABEL at 3:1"
);
row_error!(
    untimed_newline_before_lex_fault,
    r#"l1 "ziv\n" "mep\q""#,
    "E_LYRIC_NEWLINE at 3:4"
);
row_error!(timed_non_range_token, r#"l1 zib "ziv""#, "E_TIME at 3:4");
row_error!(
    timed_profile,
    r#"l1 000100..000200 "ziv" @normal"#,
    "E_BODY_TOKEN at 3:25"
);

#[test]
fn untimed_section_first() {
    let input = "lrsync v1\nl1 \"ziv\" .9 \"mep\"\n";
    assert_eq!(validate(input).unwrap_err().to_string(), "E_SECTION at 2:1");
}

#[test]
fn untimed_phase_first() {
    let input = format!("{UNTIMED}slices l2.1 \"m\" \"ep\"\nl3 \"nuv\" .9 \"gaf\"\n");
    assert_eq!(validate(&input).unwrap_err().to_string(), "E_PHASE at 7:1");
}

#[test]
fn untimed_word_limit_first() {
    let input = format!(
        "lrsync v1\nsection s1\nl1 \"{}mep\" .9\n",
        "ziv ".repeat(512)
    );
    assert_eq!(
        validate(&input).unwrap_err().to_string(),
        "E_WORD_LIMIT at 3:4"
    );
}

#[test]
fn untimed_line_limit_first() {
    let mut input = String::from("lrsync v1\nsection s1\n");
    for index in 1..=10_000 {
        input.push_str(&format!("l{index} \"ziv\"\n"));
    }
    input.push_str("l10001 \"mep\\n\" .9\n");
    assert_eq!(
        validate(&input).unwrap_err().to_string(),
        "E_LINE_LIMIT at 10003:1"
    );
}

#[test]
fn untimed_grammar_canonical_projection_and_views() {
    let input = format!("{UNTIMED}tempo 000000 120 4/4\n");
    let document = parse(&input).unwrap();
    document.check_strict().unwrap();
    assert_eq!(canonicalize(&document), input);
    let projection = to_json_projection(&document).unwrap();
    assert_eq!(
        canonicalize(&from_json_projection(&projection).unwrap()),
        input
    );
    let projection: Value = serde_json::from_str(&projection).unwrap();
    assert_eq!(
        projection["rows"][1],
        json!({"kind":"line","label":"l1","text":"ziv"})
    );
    let view: Value = serde_json::from_str(&words(&document)).unwrap();
    assert_eq!(
        view["lines"][0],
        json!({
            "label":"l1", "section":"s1", "text":"ziv",
            "words":[{"index":1,"text":"ziv","charStart":0,"charEnd":3}]
        })
    );
    assert!(cadence(&document, 4).unwrap().unwrap().is_empty());
    for row in [
        r#"l3 = "yop""#,
        r#"l3 "yop" .9"#,
        r#"l3 "yop" ="#,
        r#"l3 "yop" "vem""#,
    ] {
        let input = format!("{UNTIMED}{row}\n");
        assert_eq!(validate(&input).unwrap_err().code, "E_SYNTAX", "{row}");
    }
}

#[test]
fn untimed_corpus_roundtrip() {
    let source = include_str!("../fixtures/canonical/untimed_mixed.lrsync");
    let projection = include_str!("../fixtures/json/untimed_mixed.json");
    let document = from_json_projection(projection).unwrap();
    document.check_strict().unwrap();
    assert_eq!(canonicalize(&document), source);
    assert_eq!(
        to_json_projection(&parse(source).unwrap()).unwrap(),
        projection.trim_end()
    );
}

#[test]
fn only_timed_lines_participate_in_order() {
    let input = concat!(
        "lrsync v1\nsection s1\nl1 \"ziv\"\n",
        "l2 000100..000200 \"mep\"\nl3 \"nuv\"\n",
        "section s2\nl4 \"gaf\"\nl5 000100..000300 \"rul\"\nl6 \"kef\"\n",
    );
    validate(input).unwrap();
    for bounds in ["000099..000300", "000100..000199"] {
        let input = input.replace("000100..000300", bounds);
        let error = validate(&input).unwrap_err();
        assert_eq!((error.code, error.line), ("E_LINE_ORDER", 8));
    }
}

#[test]
fn sync_requires_a_line_range() {
    let input = format!("{UNTIMED}sync l2 1:000000..000000\n");
    let error = validate(&input).unwrap_err();
    assert_eq!(
        (error.code, error.line, error.column),
        ("E_SYNC_OUTSIDE", 6, 6)
    );
}

#[test]
fn retime_can_time_the_hook_first_and_preserves_other_bytes() {
    let input = concat!(
        "lrsync v1\n# cue\nsection s1\nl1 \"ziv\"# first\n\n",
        "l2 \"mep\"\nsection s2\nl3 \"\\u{6E}uv\" # hook\n",
        "x-studio \"dry\"\n",
    );
    let grow = || RetimeOptions {
        kept: Some(true),
        grow_line: true,
        ..RetimeOptions::default()
    };
    let (hook, document) = retime(input.as_bytes(), "l3.1", "038000..038200", grow()).unwrap();
    let expected_hook = input
        .replace("l3 \"\\u{6E}uv\"", "l3 038000..038200 \"nuv\"")
        .replace("x-studio", "sync l3 1=038000..038200\nx-studio");
    assert_eq!(hook, expected_hook);
    document.check_strict().unwrap();
    let (both, document) = retime(hook.as_bytes(), "l1.1", "000120..000190", grow()).unwrap();
    let expected_both = expected_hook
        .replace("l1 \"ziv\"", "l1 000120..000190 \"ziv\"")
        .replace("sync l3", "sync l1 1=000120..000190\nsync l3");
    assert_eq!(both, expected_both);
    document.check_strict().unwrap();
}

#[test]
fn untimed_line_and_slice_retimes_apply_their_own_status() {
    let input = format!("{UNTIMED}slices l1.1 \"z\" \"iv\"\n");
    for pointer in ["l1.1", "l1.1.2"] {
        let error = retime(
            input.as_bytes(),
            pointer,
            "000010..000020",
            RetimeOptions::default(),
        )
        .unwrap_err();
        assert_eq!(error.code, "E_SYNC_OUTSIDE");
    }
    let (slice, _) = retime(
        input.as_bytes(),
        "l1.1.2",
        "000010..000020",
        RetimeOptions {
            kept: Some(false),
            confidence: Some(".75"),
            grow_line: true,
        },
    )
    .unwrap();
    assert_eq!(
        slice,
        input.replace("l1 \"ziv\"", "l1 000010..000020 \"ziv\"")
            + "sync l1 1.2:000010..000020(.75)\n"
    );
    for (options, row) in [
        (RetimeOptions::default(), "l1 000010..000020 \"ziv\""),
        (
            RetimeOptions {
                kept: Some(true),
                ..RetimeOptions::default()
            },
            "l1 =000010..000020 \"ziv\"",
        ),
        (
            RetimeOptions {
                kept: Some(false),
                confidence: Some(".75"),
                ..RetimeOptions::default()
            },
            "l1 000010..000020 \"ziv\" .75",
        ),
    ] {
        let (edited, _) = retime(input.as_bytes(), "l1", "000010..000020", options).unwrap();
        assert_eq!(edited, input.replace("l1 \"ziv\"", row));
    }
}

#[test]
fn retime_order_failure_returns_no_edit() {
    let input = concat!(
        "lrsync v1\nsection s1\nl1 000100..000200 \"ziv\"\n",
        "l2 \"mep\"\nl3 000300..000400 \"nuv\"\n",
    )
    .to_owned();
    let before = input.clone();
    for timing in ["000050..000150", "000310..000320"] {
        let error = retime(
            input.as_bytes(),
            "l2.1",
            timing,
            RetimeOptions {
                grow_line: true,
                ..RetimeOptions::default()
            },
        )
        .unwrap_err();
        assert_eq!(error.code, "E_LINE_ORDER");
        assert_eq!(input, before);
    }
    let (edited, _) = retime(
        input.as_bytes(),
        "l2.1",
        "000200..000250",
        RetimeOptions {
            grow_line: true,
            ..RetimeOptions::default()
        },
    )
    .unwrap();
    assert_eq!(
        edited,
        before.replace("l2 \"mep\"", "l2 000200..000250 \"mep\"") + "sync l2 1:000200..000250\n"
    );
}

#[test]
fn from_lyrics_keeps_rows_and_breaks_stanzas() {
    let lyric = "\n  ziv  (mep) \nnuv\\\" #gaf\n\n\nrul\u{a0}kef\n";
    let expected = concat!(
        "lrsync v1\nmeta title \"Vem\\nZop\"\nmeta words \"5\"\nsection s1\n",
        "l1 \"  ziv  (mep) \"\nl2 \"nuv\\\\\\\" #gaf\"\nsection s2\nl3 \"rul\u{a0}kef\"\n",
    );
    assert_eq!(from_lyrics(lyric, Some("Vem\nZop")).unwrap(), expected);
    assert_eq!(from_lyrics("ziv\nmep", None).unwrap(), UNTIMED);
    assert_eq!(from_lyrics("ziv\nmep\n", None).unwrap(), UNTIMED);
    assert!(from_lyrics("ziv", Some(""))
        .unwrap()
        .contains("meta title \"\"\n"));
}

#[test]
fn from_lyrics_reports_input_rows_and_code_points() {
    for (text, code, line, column, scalar) in [
        ("", "E_LYRIC_EMPTY", 1, 1, None),
        ("\n\n", "E_LYRIC_EMPTY", 1, 1, None),
        (" ", "E_LYRIC_ROW", 1, 1, None),
        ("\nziv\n\n  \nmep", "E_LYRIC_ROW", 4, 1, None),
        ("ziv\n\nme\rp", "E_LINE_ENDING", 3, 3, Some('\r')),
        ("ziv\n\n😀\u{1ffff}", "E_CONTROL", 3, 2, Some('\u{1ffff}')),
        ("ziv\nmep\u{202e}", "E_CONTROL", 2, 4, Some('\u{202e}')),
        ("\u{feff}ziv", "E_CONTROL", 1, 1, Some('\u{feff}')),
    ] {
        let error = from_lyrics(text, None).unwrap_err();
        assert_eq!(
            (error.code, error.line, error.column, error.scalar()),
            (code, line, column, scalar)
        );
        if let Some(c) = scalar {
            assert!(error.to_string().ends_with(&format!("U+{:04X}", c as u32)));
        }
    }
    let error = from_lyrics("ziv", Some("Mep\u{2028}")).unwrap_err();
    assert_eq!(error.to_string(), "E_CONTROL at 1:4: U+2028");
}

#[test]
fn from_lyrics_title_rejects_raw_bidi() {
    for (prefix, scalar) in std::iter::once(("a", '\u{202e}')).chain(
        ('\u{202a}'..='\u{202e}')
            .chain('\u{2066}'..='\u{2069}')
            .map(|scalar| ("😀", scalar)),
    ) {
        let title = format!("{prefix}{scalar}b");
        assert_eq!(
            from_lyrics("ziv", Some(&title)).map_err(|error| error.to_string()),
            Err(format!("E_CONTROL at 1:2: U+{:04X}", scalar as u32))
        );
    }
}

#[test]
fn from_lyrics_reuses_document_limits_at_the_source_row() {
    let long_row = format!("ziv\n\n{}", "z".repeat(16_384));
    let many_words = format!("ziv\n\n{}mep", "z ".repeat(512));
    let many_lines = format!("\n{}z", "z\n".repeat(10_000));
    for (text, code, line) in [
        (long_row, "E_PHYSICAL_LINE_LIMIT", 3),
        (many_words, "E_WORD_LIMIT", 3),
        (many_lines, "E_LINE_LIMIT", 10_002),
    ] {
        let error = from_lyrics(&text, None).unwrap_err();
        assert_eq!((error.code, error.line, error.column), (code, line, 1));
    }
}

#[test]
fn from_lyrics_seeded_verbatim_and_canonical_property() {
    let mut seed = 0x7123_bada_4219_u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize
    };
    let tokens = [
        "ziv",
        "\"mep",
        "😀",
        "rul\u{a0}kef",
        "za\u{301}",
        "(nuv)",
        "gaf#",
        "\\vem",
    ];
    for _ in 0..384 {
        let mut text = String::new();
        let mut expected_rows = Vec::new();
        let mut word_count = 0;
        for _ in 0..1 + next() % 24 {
            text.push_str(&"\n".repeat(next() % 3));
            let count = 1 + next() % 10;
            word_count += count;
            let mut row = " ".repeat(next() % 3);
            for i in 0..count {
                if i > 0 {
                    row.push_str(&" ".repeat(1 + next() % 3));
                }
                row.push_str(tokens[next() % tokens.len()]);
            }
            row.push_str(&" ".repeat(next() % 3));
            text.push_str(&row);
            text.push('\n');
            expected_rows.push(row);
        }
        if next() % 2 == 0 {
            text.pop();
        }
        let canonical = from_lyrics(&text, None).unwrap();
        let document = parse(&canonical).unwrap();
        assert_eq!(canonicalize(&document), canonical);
        document.check_strict().unwrap();
        let view: Value = serde_json::from_str(&words(&document)).unwrap();
        assert_eq!(
            view["meta"],
            json!([{"key":"words","value":word_count.to_string()}])
        );
        let rows = view["lines"].as_array().unwrap();
        assert_eq!(rows.len(), expected_rows.len());
        for (line, expected) in rows.iter().zip(expected_rows) {
            assert_eq!(
                line["text"].as_str().unwrap().as_bytes(),
                expected.as_bytes()
            );
        }
    }
}

#[test]
fn from_lyrics_cli_writes_only_valid_canonical_output() {
    let run = |text: &[u8]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_lrsync"))
            .args(["from-lyrics", "--title", "--strict"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(text).unwrap();
        child.wait_with_output().unwrap()
    };
    let success = run(b"ziv\nmep");
    assert!(success.status.success());
    assert_eq!(
        success.stdout,
        from_lyrics("ziv\nmep", Some("--strict"))
            .unwrap()
            .into_bytes()
    );
    assert!(success.stderr.is_empty());
    for (input, diagnostic) in [
        (
            &b"ziv\n\nmep\r"[..],
            "error: E_LINE_ENDING at 3:4: U+000D\n",
        ),
        (&b"ziv\n\nmep\xff"[..], "error: E_UTF8 at 3:4\n"),
    ] {
        let failure = run(input);
        assert!(!failure.status.success());
        assert!(failure.stdout.is_empty());
        assert_eq!(failure.stderr, diagnostic.as_bytes());
    }
}

#[test]
fn edit_keeps_an_untimed_line_untimed() {
    let input = "lrsync v1\nmeta words \"5\"\nsection s1\nl1 \"ziv mep\"\nl2 000100..000900 \"tor nal ked\"\n";
    // Words of an untimed line: the row stays untimed, the count follows, the timed line keeps its bytes.
    let (edited, document) = edit(input.as_bytes(), "l1", "ziv mep vud").unwrap();
    assert_eq!(
        edited,
        input
            .replace("l1 \"ziv mep\"", "l1 \"ziv mep vud\"")
            .replace("meta words \"5\"", "meta words \"6\"")
    );
    assert!(document.warnings().is_empty());
    // A timed line beside untimed lines is edited as before.
    let (edited, _) = edit(input.as_bytes(), "l2", "tor nal").unwrap();
    assert_eq!(
        edited,
        input
            .replace("\"tor nal ked\"", "\"tor nal\"")
            .replace("meta words \"5\"", "meta words \"4\"")
    );
    // A file made from the artist's lyric (all lines untimed) can be edited at once.
    let made = from_lyrics("ziv mep\ntor", None).unwrap();
    let (edited, _) = edit(made.as_bytes(), "l2", "tor nal").unwrap();
    assert_eq!(
        edited,
        made.replace("l2 \"tor\"", "l2 \"tor nal\"")
            .replace("meta words \"3\"", "meta words \"4\"")
    );
    let limit = edit(made.as_bytes(), "l1", &"a ".repeat(513)).unwrap_err();
    assert_eq!(
        (limit.code, limit.line, limit.column),
        ("E_WORD_LIMIT", 4, 4)
    );
}
