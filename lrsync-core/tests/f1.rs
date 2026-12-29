use lrsync_core::{canonicalize, from_json_projection, parse, to_json_projection};
use std::process::Command;

fn base() -> &'static str {
    "lrsync v1\nsection verse\nl1 000000..001000 \"one two three\"\n"
}

fn check_roundtrip(input: &str, warning_count: usize) {
    let d = parse(input).unwrap();
    assert_eq!(d.warnings().len(), warning_count, "{input}");
    assert_eq!(d.check_strict().is_ok(), warning_count == 0);
    let c = canonicalize(&d);
    let imported = from_json_projection(&to_json_projection(&d).unwrap()).unwrap();
    assert_eq!(canonicalize(&imported), c);
    assert_eq!(imported.warnings().len(), warning_count);
    assert_eq!(parse(&c).unwrap().warnings().len(), warning_count);
}

#[test]
fn classification_uses_containment_and_registered_modes_at_every_grain() {
    let sync = "sync l1 1:000200..000600 2:000000..000300 3:000600..001000\n";
    for (expr, warnings) in [
        ("expr l1.2 +backing ~below\n", 0),
        ("expr l1.2 +adlib\n", 0),
        ("expr l1.2 +backing(0) +adlib(1)\n", 0),
        ("expr l1.1..l1.2 +backing\n", 1),
        ("expr l1 +backing\n", 1),
        ("expr verse +adlib\n", 1),
        ("expr l1.2 +x-acme:backing\n", 1),
        ("expr l1.2 ~backing\n", 1),
        ("", 1),
    ] {
        for rows in [format!("{sync}{expr}"), format!("{expr}{sync}")] {
            check_roundtrip(&format!("{}{rows}", base()), warnings);
        }
    }
}

#[test]
fn lead_checks_skip_parallel_bindings_and_parallel_checks_skip_lead() {
    for (sync, expr, warnings) in [
        (
            "1:000000..000700 2:000000..000100 3:000600..001000",
            "expr l1.2 +backing",
            1,
        ),
        (
            "1:000200..000700 2:000000..000100 3:000600..001000",
            "expr l1.1 +backing l1.3 +adlib",
            1,
        ),
        (
            "1:000000..000700 2:000000..000100 3:000700..001000",
            "expr l1.2 +backing",
            0,
        ),
    ] {
        check_roundtrip(&format!("{}sync l1 {sync}\n{expr}\n", base()), warnings);
    }
}

#[test]
fn slice_classification_and_envelopes_are_per_layer() {
    let declarations =
        "slices l1.1 \"o\" \"ne\"\nslices l1.2 \"t\" \"wo\"\nslices l1.3 \"t\" \"hree\"\n";
    let sync = "sync l1 1.1:000200..000500 1.2:000000..000100 2.1:000500..000700 2.2:000100..000200 3:000700..001000\n";
    check_roundtrip(
        &format!(
            "{}{declarations}{sync}expr l1.1.2 +adlib l1.2.2 +backing\n",
            base()
        ),
        0,
    );
    // A partial slice expression does not classify its whole-word binding.
    let sync = "sync l1 1:000200..000600 2:000000..000300 3:000600..001000\n";
    for (target, warnings) in [("l1.2.1", 1), ("l1.2.1..l1.2.2", 0), ("l1.1.2..l1.3.1", 0)] {
        check_roundtrip(
            &format!("{}{declarations}{sync}expr {target} +backing\n", base()),
            warnings,
        );
    }
    // Same-layer slice overlap still warns, even inside a parallel word.
    check_roundtrip(
        &format!(
            "{}{declarations}sync l1 2.1:000100..000300 2.2:000200..000400\nexpr l1.2 +backing\n",
            base()
        ),
        1,
    );
}

#[test]
fn parallel_timing_still_obeys_hard_invariants() {
    for (binding, code) in [
        ("1:000000..001001", "E_SYNC_OUTSIDE"),
        ("2:000000..000100 1:000000..000100", "E_SYNC_TARGET"),
        ("1:000000..000100 1:000000..000100", "E_SYNC_TARGET"),
        ("1:000200..000100", "E_RANGE"),
    ] {
        assert_eq!(
            parse(&format!("{}expr l1 +backing\nsync l1 {binding}\n", base()))
                .unwrap_err()
                .code,
            code
        );
    }
    check_roundtrip(
        &format!(
            "{}sync l1 1:001000..001000 2:001000..001000\nexpr l1.2 +backing\n",
            base()
        ),
        0,
    );
}

#[test]
fn stage_membership_does_not_classify_layers_or_require_timing() {
    check_roundtrip(
        &format!("{}stage group l1 l1.2 l1.2 ~below ~below(choice)\n", base()),
        0,
    );
    check_roundtrip(
        &format!(
            "{}sync l1 1:000000..000700 2:000100..000300\nstage backing l1.2 ~below\n",
            base()
        ),
        1,
    );
    for (row, code) in [
        ("stage group l1 ~below +backing", "E_STAGE"),
        ("stage group l1 ~below l1.2", "E_STAGE"),
        ("stage group ~below", "E_STAGE"),
        ("stage group l1 ~x-acme", "E_NAMESPACE"),
        ("stage group l1 ~x-acme +bad", "E_NAMESPACE"),
        ("stage group l1 ~below(.00)", "E_IDENTIFIER"),
        ("stage group l1 ~below(sync)", "E_IDENTIFIER"),
        ("stage group l1.2..l1.1", "E_SPAN"),
        ("stage group l1.1.01", "E_POINTER"),
    ] {
        assert_eq!(parse(&format!("{}{row}\n", base())).unwrap_err().code, code);
    }
    assert_eq!(
        parse(&format!(
            "{}stage group l1\nl2 000000..001000 \"one\"\n",
            base()
        ))
        .unwrap_err()
        .code,
        "E_PHASE"
    );
}

#[test]
fn stage_ties_use_id_even_when_first_pointer_spans_have_different_ends() {
    let a = "stage a l1.1..l1.3 ~new(choice)\n";
    let z = "stage z l1.1 ~x-acme:layout(.99)\n";
    let expected = canonicalize(&parse(&format!("{}{a}{z}", base())).unwrap());
    assert_eq!(
        canonicalize(&parse(&format!("{}{z}{a}", base())).unwrap()),
        expected
    );
    let d = parse(&expected).unwrap();
    let json = to_json_projection(&d).unwrap();
    assert!(json.contains(
        r#"{"kind":"stage","id":"a","targets":["l1.1..l1.3"],"intents":["~new(choice)"]}"#
    ));
    assert_eq!(
        canonicalize(&from_json_projection(&json).unwrap()),
        expected
    );
}

#[test]
fn cli_warnings_preserve_stdout_and_strict_rejects_every_conversion() {
    let fixture = format!(
        "{}/fixtures/malformed/parallel_same_layer.lrsync",
        env!("CARGO_MANIFEST_DIR")
    );
    for command in ["validate", "canonicalize", "to-json"] {
        let output = Command::new(env!("CARGO_BIN_EXE_lrsync"))
            .args([command, &fixture])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8(output.stderr)
            .unwrap()
            .contains("warning: E_SYNC_OVERLAP at 5:43"));
        let strict = Command::new(env!("CARGO_BIN_EXE_lrsync"))
            .args([command, "--strict", &fixture])
            .output()
            .unwrap();
        assert!(!strict.status.success());
        assert!(strict.stdout.is_empty());
    }
    let fixture = format!(
        "{}/fixtures/json-malformed/slice_overlap.json",
        env!("CARGO_MANIFEST_DIR")
    );
    for strict in [false, true] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_lrsync"));
        command.arg("from-json");
        if strict {
            command.arg("--strict");
        }
        let output = command.arg(&fixture).output().unwrap();
        assert_eq!(output.status.success(), !strict);
        assert!(String::from_utf8(output.stderr)
            .unwrap()
            .contains("warning: E_SYNC_OVERLAP"));
    }
}

#[test]
fn warnings_are_derived_in_source_order_and_hard_errors_win() {
    let input = "lrsync v1\nsection verse\nl1 000000..001000 \"one two\"\nl2 000000..001000 \"one two\"\nsync l2 1:000100..000300 2:000000..000200\nsync l1 1:000100..000300 2:000000..000200\n";
    let d = parse(input).unwrap();
    assert_eq!(
        d.warnings().iter().map(|w| w.line).collect::<Vec<_>>(),
        [5, 6]
    );
    assert_eq!(
        parse(&format!("{input}stage group l9\n")).unwrap_err().code,
        "E_POINTER"
    );
}

#[test]
fn former_overlap_rejections_are_warnings_with_preservation() {
    for input in [
        include_str!("../fixtures/malformed/sync_overlap.lrsync"),
        include_str!("../fixtures/malformed/slice_overlap.lrsync"),
        include_str!("../fixtures/malformed/parallel_same_layer.lrsync"),
    ] {
        check_roundtrip(input, 1);
    }
}

#[test]
fn section_layers_include_owned_lines_and_combine_with_word_groups() {
    let overlap = include_str!("../fixtures/malformed/parallel_section_same_layer.lrsync");
    check_roundtrip(overlap, 1);
    let warning = parse(overlap).unwrap().check_strict().unwrap_err();
    assert_eq!(
        (warning.code, warning.line, warning.column),
        ("E_SYNC_OVERLAP", 4, 26)
    );
    for mode in ["+backing", "+adlib"] {
        check_roundtrip(&overlap.replace("+backing", mode), 1);
    }
    check_roundtrip(
        include_str!("../fixtures/canonical/parallel_section_layers.lrsync"),
        0,
    );
    let output = Command::new(env!("CARGO_BIN_EXE_lrsync"))
        .args(["validate", "--strict"])
        .arg(format!(
            "{}/fixtures/malformed/parallel_section_same_layer.lrsync",
            env!("CARGO_MANIFEST_DIR")
        ))
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("warning: E_SYNC_OVERLAP at 4:26"));
}
