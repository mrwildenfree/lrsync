use lrsync_core::{canonicalize, parse};
#[test]
fn worked_example_is_valid() {
    let s = include_str!("../../spec/examples/seams-of-dreams.lrsync");
    let d = parse(s).expect("Charter example must parse");
    let c = canonicalize(&d);
    assert_eq!(
        c,
        include_str!("../fixtures/canonical/seams-of-dreams.lrsync")
    );
    assert_eq!(canonicalize(&parse(&c).unwrap()), c);
}
#[test]
fn every_spec_fence_parses() {
    let s = include_str!("../../spec/v1.md");
    for part in s.split("```lrsync\n").skip(1) {
        parse(part.split("```").next().unwrap()).expect("spec fence");
    }
}
fn base(text: &str) -> String {
    format!("lrsync v1\nsection verse\nl1 000000..001000 \"{text}\"\n")
}
#[test]
fn baseline_semantic_rejections() {
    let cases = [
        ("sync l1", "E_SYNC_TARGET"),
        ("sync l1 0:000000..000001", "E_POINTER"),
        ("sync l1 2:000000..000100 1:000100..000200", "E_SYNC_TARGET"),
        ("sync l1 1.1:000000..000100", "E_SLICE"),
        ("expr l1", "E_EXPR_EMPTY"),
        ("expr l1 +accent @normal", "E_EXPR_ORDER"),
        ("expr l1 @normal @impact", "E_EXPR_PROFILE"),
        ("expr l1 @normal(.50)", "E_EXPR_PROFILE"),
        ("expr l1 +accent(soft)", "E_EXPR_PARAMETER"),
        ("expr l1 ~x-vendor", "E_NAMESPACE"),
        ("expr l1.01 +accent", "E_POINTER"),
        ("expr l1.1..l1.1 +accent", "E_SPAN"),
        ("expr l1..l1.2 +accent", "E_SPAN"),
        ("expr l1.2..l1.1 +accent", "E_SPAN"),
        ("expr l1.1.1 +accent", "E_SLICE"),
        ("rel rhyme pair verse l1", "OK"),
        ("stage l1 000001:pos(.50,.50)", "E_IDENTIFIER"),
        ("stage l1 000001:pos()", "E_IDENTIFIER"),
        ("x-vendor l9 \"opaque\"", "E_EXTENSION_POINTER"),
        ("expr l1 +x-vendor:mode(choice) ~free(choice)", "OK"),
    ];
    for (row, code) in cases {
        let input = base("one two") + row + "\n";
        match parse(&input) {
            Ok(_) => assert_eq!(code, "OK", "{row}"),
            Err(e) => assert_eq!(e.code, code, "{row}: {e}"),
        }
    }
}
#[test]
fn arbitrary_width_labels_and_versions_do_not_overflow() {
    let s = base("one two")
        .replace("l1 ", "l999999999999999999999999999999999999999 ")
        .replace("v1\n", "v99999999999999999999999999999999\n");
    let c = canonicalize(&parse(&s).unwrap());
    assert!(c.contains("l999999999999999999999999999999999999999 "));
    assert_eq!(canonicalize(&parse(&c).unwrap()), c);
}
#[test]
fn decoded_spaces_create_boundaries_and_unicode_is_not_normalized() {
    let s = base("a\\u{20}b e\u{301}") + "sync l1 2:000000..000100\n";
    let c = canonicalize(&parse(&s).unwrap());
    assert!(c.contains("meta words \"3\""));
    assert!(c.contains("a b e\u{301}"));
    for text in ["我爱你 hello", "ไทย hello", "한글 hello"] {
        assert_eq!(
            parse(&(base(text) + "expr l1.1 +accent\n"))
                .unwrap_err()
                .code,
            "E_BOUNDARIES"
        );
        assert!(parse(&base(text)).is_ok())
    }
}
#[test]
fn extension_bytes_and_stable_pointer_sort_are_preserved() {
    let s=base("one two")+"x-acme \"unscoped\"\nx-acme l1.2 \"\\u{000041}\" # removed\nx-acme verse \"section\"\nx-acme l1 \"line-a\"\nx-acme l1 \"line-b\"\n";
    let c = canonicalize(&parse(&s).unwrap());
    assert!(c.ends_with("x-acme verse \"section\"\nx-acme l1 \"line-a\"\nx-acme l1 \"line-b\"\nx-acme l1.2 \"\\u{000041}\"\nx-acme \"unscoped\"\n"));
}
#[test]
fn expression_span_length_order_and_split_folding() {
    let s = base("one two three")
        + "expr l1.1..l1.3 +fade\nexpr l1.1..l1.2 +swell\nexpr l1.1 +accent\nexpr l1 @normal\n";
    assert!(canonicalize(&parse(&s).unwrap())
        .ends_with("expr l1 @normal l1.1 +accent l1.1..l1.2 +swell l1.1..l1.3 +fade\n"));
}
#[test]
fn error_positions_count_unicode_scalars() {
    let e = parse(&(base("one two") + "expr l1 +accent(bad)\n")).unwrap_err();
    assert_eq!((e.code, e.line, e.column), ("E_EXPR_PARAMETER", 4, 9));
    let e = parse("lrsync v1\nmeta title \"é\\q\"\n").unwrap_err();
    assert_eq!((e.code, e.line, e.column), ("E_ESCAPE", 2, 15));
}
#[test]
fn empty_bindings_at_line_end_are_contained() {
    assert!(parse(&(base("one two") + "sync l1 1:001000..001000 2:001000..001000\n")).is_ok());
}
#[test]
fn retired_grammar_is_rejected() {
    for row in [
        "line 0 1 \"old\"",
        "expr line 0 @normal",
        "@x-wf:profile \"old\"",
    ] {
        assert!(parse(&(base("one two") + row + "\n")).is_err());
    }
}
#[test]
fn section_and_phase_rules() {
    for (s, code) in [
        ("lrsync v1\nsection verse\n", "E_SECTION"),
        ("lrsync v1\nl1 000000..000100 \"one\"\n", "E_SECTION"),
        (&*(base("one two") + "meta title \"late\"\n"), "E_PHASE"),
        (
            &*(base("one two") + "expr l1 @normal\nl2 000000..001000 \"late\"\n"),
            "E_PHASE",
        ),
    ] {
        assert_eq!(parse(s).unwrap_err().code, code)
    }
}
#[test]
fn spec_example_and_file_are_byte_identical() {
    let s = include_str!("../../spec/v1.md");
    let fence = s
        .split("```lrsync\n")
        .nth(1)
        .unwrap()
        .split("```")
        .next()
        .unwrap();
    assert_eq!(
        fence,
        include_str!("../../spec/examples/seams-of-dreams.lrsync")
    );
}
#[test]
fn presentation_and_lexical_rules() {
    let s = base("one two");
    for (input, code) in [
        (s.trim_end_matches('\n').to_owned(), "E_FINAL_LF"),
        (s.replace('\n', "\r\n"), "E_LINE_ENDING"),
        (s.replace("section verse", "section  verse"), "E_WHITESPACE"),
        (s.replace("section verse", " section verse"), "E_WHITESPACE"),
        (s.replace("section verse", "section verse "), "E_WHITESPACE"),
        (base("one\\ntwo"), "E_LYRIC_NEWLINE"),
        (s.replace("000000..", "0.."), "E_TIME"),
    ] {
        assert_eq!(parse(&input).unwrap_err().code, code)
    }
    assert_eq!(
        canonicalize(&parse(&(s.clone() + "\n# presentation comment\n\n")).unwrap()),
        canonicalize(&parse(&s).unwrap())
    );
}
#[test]
fn invalid_utf8_has_byte_position() {
    let mut bytes = b"lrsync v1\nmeta title \"".to_vec();
    bytes.extend_from_slice("é".as_bytes());
    bytes.push(0xff);
    let e = lrsync_core::parse_bytes(&bytes).unwrap_err();
    assert_eq!((e.code, e.line, e.column), ("E_UTF8", 2, 15));
}

#[test]
fn section_precedes_its_first_line_for_every_segment_kind() {
    let input = base("one two")
        + "expr l1 @normal\nexpr verse @impact\n"
        + "rel rhyme line l1 l1.2\nrel rhyme sec verse l1\n"
        + "x-acme l1 \"line\"\nx-acme verse \"section\"\n";
    assert!(canonicalize(&parse(&input).unwrap()).ends_with(
        "expr verse @impact\nexpr l1 @normal\nrel rhyme sec verse l1\nrel rhyme line l1 l1.2\nx-acme verse \"section\"\nx-acme l1 \"line\"\n"
    ));
}

#[test]
fn sync_requires_explicit_boundaries_for_cjk() {
    assert_eq!(
        parse(&(base("我爱你") + "sync l1 1:000000..000100\n"))
            .unwrap_err()
            .code,
        "E_BOUNDARIES"
    );
}

#[test]
fn gaps_between_labels_preserve_identity_and_pointer_resolution() {
    let input = "lrsync v1\nsection verse\nl2 000000..001000 \"one\"\nl7 001000..002000 \"two\"\nl19 002000..003000 \"three\"\nsync l19 1:002000..003000\nexpr l7.1 +accent\nrel rhyme pair l2 l19\n";
    let expected = input.replace("lrsync v1\n", "lrsync v1\nmeta words \"3\"\n");
    assert_eq!(canonicalize(&parse(input).unwrap()), expected);
    assert_eq!(
        parse(&(input.to_owned() + "expr l3 @normal\n"))
            .unwrap_err()
            .code,
        "E_POINTER"
    );
}

#[test]
fn pointer_resolution_performance() {
    use std::{
        fmt::Write,
        time::{Duration, Instant},
    };
    let mut input = String::from("lrsync v1\n");
    for i in 1..=10_000 {
        writeln!(input, "section s{i}\nl{i} 000000..001000 \"a\"").unwrap();
    }
    let targets = (9745..=10_000)
        .map(|i| format!("l{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    for i in 0..425 {
        writeln!(input, "rel rhyme r{i} {targets}").unwrap();
    }
    assert_eq!(input.len(), 1_047_288);
    assert_eq!(input.lines().map(str::len).max(), Some(1551));
    let budget = if cfg!(debug_assertions) {
        Duration::from_secs(3)
    } else {
        Duration::from_millis(500)
    };
    let start = Instant::now();
    let canonical = canonicalize(&parse(&input).unwrap());
    let elapsed = start.elapsed();
    eprintln!("within-limits (10k sections/lines, 425 x 256 rel targets): {elapsed:?}");
    assert!(canonical.len() <= 1_048_576);
    assert!(elapsed < budget, "within-limits: {elapsed:?} >= {budget:?}");
}

#[test]
fn oversized_line_rejected_before_pointer_work() {
    assert_eq!(
        parse(&base(&"a ".repeat(100_000))).unwrap_err().code,
        "E_PHYSICAL_LINE_LIMIT"
    );
}
