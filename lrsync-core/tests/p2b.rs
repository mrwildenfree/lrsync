use lrsync_core::{canonicalize, parse, parse_bytes};
use std::{fs, path::PathBuf};
fn base(text: &str) -> String {
    format!("lrsync v1\nsection verse\nl1 000000..001000 \"{text}\"\n")
}
fn rejects(s: &str, code: &str) {
    assert_eq!(parse(s).unwrap_err().code, code);
}
#[test]
fn limits_generated() {
    rejects(&"x".repeat(1_048_577), "E_PAYLOAD_LIMIT");
    rejects(
        &(base("a") + "#" + &"x".repeat(16_384) + "\n"),
        "E_PHYSICAL_LINE_LIMIT",
    );
    let mut lines = String::from("lrsync v1\nsection verse\n");
    for i in 1..=10_001 {
        lines.push_str(&format!("l{i} 000000..000001 \"\"\n"));
    }
    rejects(&lines, "E_LINE_LIMIT");
    rejects(&base(&vec!["a"; 513].join(" ")), "E_WORD_LIMIT");
    let mut rel = base(&vec!["a"; 257].join(" ")) + "rel rhyme r";
    for i in 1..=257 {
        rel.push_str(&format!(" l1.{i}"));
    }
    rel.push('\n');
    rejects(&rel, "E_REL_LIMIT");
    // limits/expr_fold_overflow: every source row is short and within limits.
    let mut fold = base(&vec!["a"; 512].join(" "));
    for i in 1..=512 {
        fold.push_str(&format!("expr l1.{i} ~{}\n", "a".repeat(40)));
    }
    let e = parse(&fold).unwrap_err();
    assert_eq!((e.code, e.line, e.column), ("E_PHYSICAL_LINE_LIMIT", 4, 1));
    // limits/meta_words_insertion_overflow: exactly 1 MiB of retained rows.
    let mut insert = base("a");
    while 1_048_576 - insert.len() > 16_000 {
        insert.push_str(&format!("x-acme \"{}\"\n", "x".repeat(15_990)));
    }
    let remaining = 1_048_576 - insert.len();
    insert.push_str(&format!("x-acme \"{}\"\n", "x".repeat(remaining - 10)));
    assert_eq!(insert.len(), 1_048_576);
    let e = parse(&insert).unwrap_err();
    assert_eq!((e.code, e.line, e.column), ("E_PAYLOAD_LIMIT", 1, 1));
    assert!(parse(&base(&vec!["a"; 512].join(" "))).is_ok());
}
#[test]
fn unicode_safety_and_exact_escape_set() {
    for c in [
        '\0',
        '\t',
        '\u{7f}',
        '\u{85}',
        '\u{2028}',
        '\u{2029}',
        '\u{feff}',
        '\u{fffe}',
        '\u{fdd0}',
        '\u{10ffff}',
        '\u{202e}',
        '\u{2067}',
    ] {
        rejects(&base(&format!("a{c}b")), "E_CONTROL");
        rejects(&(base("a") + &format!("# a{c}b\n")), "E_CONTROL");
        rejects(
            &(base("a").replace("v1", "v9") + &format!("zap a{c}b\n")),
            if c == '\t' {
                "E_WHITESPACE"
            } else {
                "E_CONTROL"
            },
        );
    }
    for c in [0xFDD0, 0xFFFE, 0x10FFFF] {
        rejects(&base(&format!("\\u{{{c:X}}}")), "E_ESCAPE");
    }
    for c in (0x202a..=0x202e).chain(0x2066..=0x2069) {
        let s = base(&format!("\\u{{{c:X}}}"));
        let canonical = canonicalize(&parse(&s).unwrap());
        assert!(canonical.contains(&format!("\\u{{{c:X}}}")));
        assert_eq!(canonicalize(&parse(&canonical).unwrap()), canonical);
    }
}
#[test]
fn ordering_and_wrong_codes() {
    rejects(&(base("a") + "# a\t\n"), "E_CONTROL");
    rejects(&(base("a") + "# a\u{2028}\n"), "E_CONTROL");
    for (s, code, line, col) in [
        ("lrsync v0", "E_HEADER", 1, 8),
        ("lrsync v01", "E_HEADER", 1, 8),
        ("lrsync v1.2", "E_HEADER", 1, 8),
        ("lrsync v1\nzap bad\r\n", "E_UNKNOWN_STATEMENT", 2, 1),
        ("lrsync v1\nsection verse @dense\n", "E_BODY_TOKEN", 2, 15),
    ] {
        let e = parse(s).unwrap_err();
        assert_eq!((e.code, e.line, e.column), (code, line, col));
    }
    assert_eq!(
        parse_bytes(b"\xef\xbb\xbflrsync v1\n\xff")
            .unwrap_err()
            .code,
        "E_BOM"
    );
    for (row, code) in [
        ("expr @dense", "E_EXPR_EMPTY"),
        ("expr l1 ~foo(l1)", "E_IDENTIFIER"),
        ("expr l1.2. +accent", "E_POINTER"),
        ("expr l1.2.0 +accent", "E_POINTER"),
        ("expr l1 +swell(.5", "E_EXPR_PARAMETER"),
    ] {
        rejects(&(base("one two") + row + "\n"), code);
    }
}
#[test]
fn seeded_fuzz_12000_inputs_and_fixture_closure() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let mut paths = Vec::new();
    for dir in fs::read_dir(root).unwrap() {
        for p in fs::read_dir(dir.unwrap().path()).unwrap() {
            let p = p.unwrap().path();
            if p.extension().is_some_and(|x| x == "lrsync") {
                paths.push(p);
            }
        }
    }
    paths.sort();
    let fixtures: Vec<String> = paths
        .iter()
        .map(|p| String::from_utf8_lossy(&fs::read(p).unwrap()).into_owned())
        .collect();
    fn closure(s: &str) {
        if let Ok(d) = parse(s) {
            let c = canonicalize(&d);
            assert_eq!(canonicalize(&parse(&c).unwrap()), c);
        }
    }
    for s in &fixtures {
        closure(s);
    }
    let mut seed = 0x7123_bada_4219_u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize
    };
    let alphabet = [
        'a', '0', ' ', '\n', '\r', '\t', '"', '\\', '#', '@', '+', '~', 'é', '\u{202e}', '我',
        '👩', '.', '(', ')',
    ];
    for i in 0..12_000 {
        let mut chars: Vec<char> = if i % 2 == 0 {
            fixtures[(i / 2) % fixtures.len()].chars().collect()
        } else {
            vec![]
        };
        if i % 2 == 0 {
            let at = next() % (chars.len() + 1);
            if at < chars.len() {
                chars.remove(at);
            }
            chars.insert(at.min(chars.len()), alphabet[next() % alphabet.len()]);
        } else {
            for _ in 0..next() % 256 {
                chars.push(alphabet[next() % alphabet.len()]);
            }
        }
        closure(&chars.into_iter().collect::<String>());
    }
}

#[test]
fn future_version_does_not_waive_known_checks() {
    rejects(&(base("a") + "zap future\n"), "E_UNKNOWN_STATEMENT");
    rejects(
        &(base("a").replace("v1", "v9") + "sync l1 2:000000..000001\n"),
        "E_POINTER",
    );
    rejects(
        &(base("a").replace("v1", "v9") + "expr l9 +future\n"),
        "E_POINTER",
    );
}

#[test]
fn deferred_word_boundaries_do_not_hide_other_row_errors() {
    let dsl = concat!(
        "lrsync v2\nsection verse\nl1 000000..001000 \"霧鈴搖\"\n",
        "# fixture-wordmarks is a placeholder keyword for a future declaration.\n",
        "fixture-wordmarks l1 \"0 1 3\"\n",
    );
    for (row, code) in [
        ("sync l1 1:000000..001001", "E_SYNC_OUTSIDE"),
        ("sync l1 1:000000..000300 2:bogus", "E_TIME"),
        ("sync l1 4:000000..000300", "E_POINTER"),
        ("expr l1.2 +soft l9 +soft", "E_POINTER"),
        ("stage mist l1.2 l9", "E_POINTER"),
        ("slices l1.2 \"鈴\"", "E_SLICE"),
    ] {
        rejects(&(dsl.to_owned() + row + "\n"), code);
    }
    let dsl = format!(
        "{dsl}slices l1.2 \"鈴\" \"搖\"\nsync l1 2.1:000000..000300\nexpr l1.2 +soft\nrel rhyme mist l1.2 l1.1\nstage mist l1.2\nx-mist l1.2 \"shade\"\n"
    );
    let document = parse(&dsl).unwrap();
    assert!(document.has_forward_content());
    assert_eq!(
        document.check_strict().unwrap_err().code,
        "W_FORWARD_CONTENT"
    );
    assert_eq!(canonicalize(&document), dsl);
    assert!(!lrsync_core::words(&document).contains("\"slices\""));
}

#[test]
fn round1_regressions() {
    for name in [
        "v1_quoted_unknown_statement",
        "recovery_rel_control",
        "recovery_expr_control",
        "recovery_expr_tab",
        "recovery_rel_utf8",
        "recovery_expr_utf8",
        "recovery_meta_cr",
        "recovery_lyric_cr",
        "bare_nul",
        "bare_esc",
        "bare_c1",
        "rel_limit_identifier",
        "rel_limit_duplicate",
    ] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/malformed")
            .join(format!("{name}.lrsync"));
        let e = parse_bytes(&fs::read(&path).unwrap()).unwrap_err();
        assert_eq!(
            e.to_string(),
            fs::read_to_string(path.with_extension("code"))
                .unwrap()
                .trim(),
            "{name}"
        );
    }
    for row in ["lzap \"x\"", "lzap x \"x\""] {
        let e = parse(&(base("a") + row + "\n")).unwrap_err();
        assert_eq!((e.code, e.column), ("E_UNKNOWN_STATEMENT", 1));
    }
    for (row, code) in [
        (r#"lang "\u{FFFE}""#, "E_ESCAPE"),
        (r#"lang "\q""#, "E_ESCAPE"),
        ("lang \"a\u{202e}b\"", "E_CONTROL"),
    ] {
        rejects(&(base("a").replace("v1", "v9") + row + "\n"), code);
    }
    let s = include_str!("../fixtures/forward/v9_quoted_statement.lrsync");
    let d = parse(s).unwrap();
    assert!(d.has_forward_content());
    assert_eq!(canonicalize(&d), s);
}

#[test]
fn recovery_keeps_complete_earlier_faults() {
    let e = parse_bytes(b"lrsync v1\xff").unwrap_err();
    assert_eq!((e.code, e.line, e.column), ("E_UTF8", 1, 10));
    for (row, code, col) in [
        (&b"rel rhyme L1 l1.1 \xff\n"[..], "E_IDENTIFIER", 11),
        (&b"expr l9 \xff\n"[..], "E_POINTER", 6),
        (&b"expr l1 +soft\0 \xff\n"[..], "E_CONTROL", 14),
        (&b"rel rhyme r l1.1 l1.1 \xff\n"[..], "E_REL_TARGETS", 18),
    ] {
        let mut input = base("one two").into_bytes();
        input.extend_from_slice(row);
        let e = parse_bytes(&input).unwrap_err();
        assert_eq!((e.code, e.line, e.column), (code, 4, col));
    }
}
