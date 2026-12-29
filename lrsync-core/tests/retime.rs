use lrsync_core::{retime, retime_many, ParseError, RetimeChange, RetimeOptions};

const SOURCE: &str = concat!(
    "lrsync v1\n",
    "section verse\n",
    "l1 000100..001000 \"\\u{6F}ne two\" .98 # lyric note\n",
    "\n",
    "# cue between the lyric and the sync row: é\n",
    "sync l1 1:000100..000200 2:000300..000400\n",
);

fn edit(source: &str, pointer: &str, timing: &str) -> String {
    retime(source.as_bytes(), pointer, timing, RetimeOptions::default())
        .unwrap()
        .0
}

#[test]
fn first_valid_lyric_row_is_canonicalized_in_place() {
    let source = SOURCE.replace("two\"", "tŵo#\"");
    assert_eq!(
        edit(&source, "l1", "000050..001000"),
        source.replace(
            "l1 000100..001000 \"\\u{6F}ne tŵo#\" .98",
            "l1 000050..001000 \"one tŵo#\" .98",
        ),
    );
}

#[test]
fn forward_rows_and_word_assertions_block_edits() {
    for source in [
        &include_bytes!("../fixtures/forward/v2_phase_neutral.lrsync")[..],
        &include_bytes!("../fixtures/forward/v2_cjk_boundaries.lrsync")[..],
        &include_bytes!("../fixtures/forward/v2_cjk_words.lrsync")[..],
    ] {
        let error = retime(source, "l1", "000050..001000", RetimeOptions::default()).unwrap_err();
        assert_eq!(error.code, "E_FORWARD_EDIT");
    }
}

#[test]
fn lyric_row_directly_after_header_still_requires_a_section() {
    let source = "lrsync v1\nl1 000100..001000 \"one two\"\n";
    assert_eq!(
        retime(
            source.as_bytes(),
            "l1",
            "000050..001000",
            RetimeOptions::default()
        )
        .unwrap_err(),
        ParseError {
            code: "E_SECTION",
            line: 2,
            column: 1,
            message: None,
            detail: None,
        },
    );
}

#[test]
fn last_row_with_final_lf_keeps_intervening_comments_and_blank_lines() {
    let edited = edit(SOURCE, "l1.1", "000125..000200");
    assert_eq!(
        edited,
        SOURCE.replace("1:000100..000200", "1:000125..000200")
    );
    assert_eq!(
        edited
            .split('\n')
            .zip(SOURCE.split('\n'))
            .filter(|(a, b)| a != b)
            .count(),
        1
    );
}

#[test]
fn sync_edit_keeps_the_comment_and_its_separator() {
    for suffix in [" # note", "# note", " # café 🌙"] {
        let source = SOURCE.replace("2:000300..000400", &format!("2:000300..000400{suffix}"));
        assert_eq!(
            edit(&source, "l1.1", "000125..000200"),
            source.replace("1:000100..000200", "1:000125..000200")
        );
    }
}

#[test]
fn multiple_spaces_before_an_inline_comment_still_fail() {
    let source = SOURCE.replace("2:000300..000400", "2:000300..000400  # note");
    assert_eq!(
        retime(
            source.as_bytes(),
            "l1.1",
            "000125..000200",
            RetimeOptions::default()
        )
        .unwrap_err(),
        ParseError {
            code: "E_WHITESPACE",
            line: 6,
            column: 43,
            message: None,
            detail: None,
        },
    );
}

#[test]
fn last_row_without_final_lf_still_fails_at_the_row_end() {
    let source = SOURCE.strip_suffix('\n').unwrap();
    assert_eq!(
        retime(
            source.as_bytes(),
            "l1.1",
            "000125..000200",
            RetimeOptions::default()
        )
        .unwrap_err(),
        ParseError {
            code: "E_FINAL_LF",
            line: 6,
            column: 42,
            message: None,
            detail: None,
        },
    );
}

#[test]
fn leading_bom_still_fails_at_the_header() {
    let source = format!("\u{feff}{SOURCE}");
    assert_eq!(
        retime(
            source.as_bytes(),
            "l1.1",
            "000125..000200",
            RetimeOptions::default()
        )
        .unwrap_err(),
        ParseError {
            code: "E_BOM",
            line: 1,
            column: 1,
            message: None,
            detail: None,
        },
    );
}

#[test]
fn two_word_edits_preserve_surrounding_rows_and_the_first_edit() {
    let first = edit(SOURCE, "l1.1", "000125..000200");
    let second = edit(&first, "l1.2", "000325..000400");
    assert_eq!(
        second,
        SOURCE.replace(
            "1:000100..000200 2:000300..000400",
            "1:000125..000200 2:000325..000400",
        )
    );
}

#[test]
fn canonical_input_keeps_the_previous_output() {
    let source = include_str!("../fixtures/canonical/seams-of-dreams.lrsync");
    assert_eq!(
        edit(source, "l1.3", "012850..013000"),
        source.replace("3:012800..013000", "3:012850..013000")
    );
}

#[test]
fn grow_line_only_replaces_the_lyric_and_sync_rows() {
    let (edited, document) = retime(
        SOURCE.as_bytes(),
        "l1.1",
        "000050..000200",
        RetimeOptions {
            grow_line: true,
            ..RetimeOptions::default()
        },
    )
    .unwrap();
    let expected = SOURCE
        .replace(
            "l1 000100..001000 \"\\u{6F}ne two\" .98",
            "l1 000050..001000 \"one two\" .98",
        )
        .replace("1:000100..000200", "1:000050..000200");
    assert_eq!(edited, expected);
    assert!(document.warnings().is_empty());
}

#[test]
fn retime_many_batches_words_slices_line_growth_and_new_sync_rows_deterministically() {
    let source = concat!(
        "lrsync v1\n",
        "section verse\n",
        "l1 000100..001000 \"velvet lantern\" .95 # line note\n",
        "l2 \"copper glow\"\n",
        "l10 002000..003000 \"amber dusk\"\n",
        "slices l1.2 \"lan\" \"tern\"\n",
        "\n",
        "# keep comment\n",
        "sync l1 1:000100..000400(.80) 2.1:000450..000650 2.2:000650..000900 # sync note\n",
        "sync l10 1:002100..002400\n",
        "expr l1.1 +accent\n",
    );
    let changes = [
        RetimeChange {
            pointer: "l1.1",
            timing: "000050..000400",
            options: RetimeOptions {
                kept: Some(true),
                confidence: None,
                grow_line: true,
            },
        },
        RetimeChange {
            pointer: "l1.2.1",
            timing: "000420..000660",
            options: RetimeOptions {
                kept: Some(true),
                confidence: None,
                grow_line: false,
            },
        },
        RetimeChange {
            pointer: "l1.2.2",
            timing: "000660..001050",
            options: RetimeOptions {
                kept: Some(true),
                confidence: None,
                grow_line: true,
            },
        },
        RetimeChange {
            pointer: "l2.2",
            timing: "001400..001700",
            options: RetimeOptions {
                kept: Some(true),
                confidence: None,
                grow_line: true,
            },
        },
        RetimeChange {
            pointer: "l2.1",
            timing: "001100..001350",
            options: RetimeOptions {
                kept: Some(true),
                confidence: None,
                grow_line: true,
            },
        },
        RetimeChange {
            pointer: "l10.2",
            timing: "002500..002900",
            options: RetimeOptions {
                kept: Some(false),
                confidence: Some(".72"),
                grow_line: false,
            },
        },
    ];
    let (batched, doc) = retime_many(source.as_bytes(), &changes).unwrap();
    assert!(doc.warnings().is_empty());

    // Must match applying each change sequentially through single `retime`.
    let mut stepped = source.to_owned();
    for change in &changes {
        stepped = retime(
            stepped.as_bytes(),
            change.pointer,
            change.timing,
            change.options,
        )
        .unwrap()
        .0;
    }
    assert_eq!(batched, stepped);
    assert!(batched.contains("# line note\n"));
    assert!(batched.contains("# keep comment\n"));
    assert!(batched.contains("# sync note\n"));
    assert!(batched.contains("sync l2 1=001100..001350 2=001400..001700\nsync l10 "));
}

#[test]
fn retime_many_allows_transient_invalid_state_and_rejects_atomically_on_error() {
    let source = concat!(
        "lrsync v1\n",
        "section verse\n",
        "l1 000100..001000 \"velvet lantern\"\n",
        "l2 001000..002000 \"copper glow\"\n",
        "sync l1 1:000100..000400 2:000500..000900\n",
    );
    // Moving l1 past l2 transiently succeeds because l2 also moves in the same batch.
    let (moved, _) = retime_many(
        source.as_bytes(),
        &[
            RetimeChange {
                pointer: "l1",
                timing: "001100..001900",
                options: RetimeOptions::default(),
            },
            RetimeChange {
                pointer: "l1.1",
                timing: "001100..001400",
                options: RetimeOptions {
                    kept: Some(true),
                    ..RetimeOptions::default()
                },
            },
            RetimeChange {
                pointer: "l1.2",
                timing: "001500..001900",
                options: RetimeOptions {
                    kept: Some(true),
                    ..RetimeOptions::default()
                },
            },
            RetimeChange {
                pointer: "l2",
                timing: "002000..003000",
                options: RetimeOptions::default(),
            },
        ],
    )
    .unwrap();
    assert!(moved.contains("l1 001100..001900"));
    assert!(moved.contains("l2 002000..003000"));

    // Empty batch returns source verbatim.
    let (same, _) = retime_many(source.as_bytes(), &[]).unwrap();
    assert_eq!(same, source);

    // A bad edit anywhere rejects the whole batch.
    let err = retime_many(
        source.as_bytes(),
        &[
            RetimeChange {
                pointer: "l1.1",
                timing: "000150..000400",
                options: RetimeOptions {
                    kept: Some(true),
                    ..RetimeOptions::default()
                },
            },
            RetimeChange {
                pointer: "l99.1",
                timing: "000500..000900",
                options: RetimeOptions::default(),
            },
        ],
    )
    .unwrap_err();
    assert_eq!(err.code, "E_POINTER");
    assert_eq!((err.line, err.column), (1, 1));
}
