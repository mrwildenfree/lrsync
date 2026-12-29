use std::path::PathBuf;
use std::process::Command;

fn fixture_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(relative)
}

fn lrsync_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lrsync")
}

#[test]
fn cli_validate_accepts_canonical_fixture() {
    let output = Command::new(lrsync_bin())
        .arg("validate")
        .arg(fixture_path("canonical/minimal.lrsync"))
        .output()
        .expect("validate command runs");

    assert!(output.status.success(), "status: {}", output.status);
    assert!(output.stdout.is_empty(), "stdout should be empty");
}

#[test]
fn cli_validate_expression_tier_accepts_expression_fixture() {
    let output = Command::new(lrsync_bin())
        .arg("validate")
        .arg("--tier")
        .arg("expression")
        .arg(fixture_path("canonical/expression_line_assignment.lrsync"))
        .output()
        .expect("validate command runs");

    assert!(output.status.success(), "status: {}", output.status);
    assert!(output.stdout.is_empty(), "stdout should be empty");
    let message = String::from_utf8(output.stderr).unwrap();
    for family in ["~ intents", "x- extensions", "stage groups"] {
        assert!(message.contains(family));
    }
}

#[test]
fn cli_validate_core_tier_accepts_expression_fixture() {
    let output = Command::new(lrsync_bin())
        .arg("validate")
        .arg("--tier")
        .arg("core")
        .arg(fixture_path("canonical/expression_line_assignment.lrsync"))
        .output()
        .expect("validate command runs");
    let stderr = String::from_utf8(output.stderr).expect("stderr is utf8");

    assert!(output.status.success(), "status should succeed");
    assert!(output.stdout.is_empty(), "stdout should be empty");
    assert!(
        stderr.contains("uninterpreted families"),
        "unexpected stderr: {stderr}"
    );
}

#[test]
fn cli_validate_relation_tier_accepts_relation_fixture() {
    let output = Command::new(lrsync_bin())
        .arg("validate")
        .arg("--tier")
        .arg("relation")
        .arg(fixture_path("canonical/relation_line_rhyme.lrsync"))
        .output()
        .expect("validate command runs");

    assert!(output.status.success(), "status: {}", output.status);
    assert!(output.stdout.is_empty(), "stdout should be empty");
    let message = String::from_utf8(output.stderr).unwrap();
    for family in ["~ intents", "x- extensions", "stage groups"] {
        assert!(message.contains(family));
    }
}

#[test]
fn cli_validate_expression_tier_accepts_relation_fixture() {
    let output = Command::new(lrsync_bin())
        .arg("validate")
        .arg("--tier")
        .arg("expression")
        .arg(fixture_path("canonical/relation_line_rhyme.lrsync"))
        .output()
        .expect("validate command runs");
    let stderr = String::from_utf8(output.stderr).expect("stderr is utf8");

    assert!(output.status.success(), "status should succeed");
    assert!(output.stdout.is_empty(), "stdout should be empty");
    assert!(
        stderr.contains("uninterpreted families"),
        "unexpected stderr: {stderr}"
    );
}

#[test]
fn cli_canonicalize_writes_canonical_bytes_to_stdout() {
    let output = Command::new(lrsync_bin())
        .arg("canonicalize")
        .arg(fixture_path(
            "normalization/metadata_order_and_time_precision.input.lrsync",
        ))
        .output()
        .expect("canonicalize command runs");
    let expected = std::fs::read(fixture_path(
        "normalization/metadata_order_and_time_precision.expected.lrsync",
    ))
    .expect("expected fixture reads");

    assert!(output.status.success(), "status: {}", output.status);
    assert_eq!(output.stdout, expected);
    assert!(output.stderr.is_empty(), "stderr should be empty");
}

#[test]
fn cli_to_json_writes_projection_bytes_to_stdout() {
    let output = Command::new(lrsync_bin())
        .arg("to-json")
        .arg(fixture_path("canonical/minimal.lrsync"))
        .output()
        .expect("to-json command runs");
    let expected = std::fs::read(fixture_path("json/minimal.json")).expect("json fixture reads");

    assert!(output.status.success(), "status: {}", output.status);
    assert_eq!(output.stdout, expected);
    assert!(output.stderr.is_empty(), "stderr should be empty");
}

#[test]
fn cli_to_json_writes_relation_projection_bytes_to_stdout() {
    let output = Command::new(lrsync_bin())
        .arg("to-json")
        .arg(fixture_path("canonical/relation_line_rhyme.lrsync"))
        .output()
        .expect("to-json command runs");
    let expected =
        std::fs::read(fixture_path("json/relation_line_rhyme.json")).expect("json fixture reads");

    assert!(output.status.success(), "status: {}", output.status);
    assert_eq!(output.stdout, expected);
    assert!(output.stderr.is_empty(), "stderr should be empty");
}

#[test]
fn cli_from_json_writes_canonical_bytes_to_stdout() {
    let output = Command::new(lrsync_bin())
        .arg("from-json")
        .arg(fixture_path("json/minimal.json"))
        .output()
        .expect("from-json command runs");
    let expected =
        std::fs::read(fixture_path("canonical/minimal.lrsync")).expect("canonical fixture reads");

    assert!(output.status.success(), "status: {}", output.status);
    assert_eq!(output.stdout, expected);
    assert!(output.stderr.is_empty(), "stderr should be empty");
}

#[test]
fn cli_from_json_writes_relation_canonical_bytes_to_stdout() {
    let output = Command::new(lrsync_bin())
        .arg("from-json")
        .arg(fixture_path("json/relation_line_rhyme.json"))
        .output()
        .expect("from-json command runs");
    let expected = std::fs::read(fixture_path("canonical/relation_line_rhyme.lrsync"))
        .expect("canonical fixture reads");

    assert!(output.status.success(), "status: {}", output.status);
    assert_eq!(output.stdout, expected);
    assert!(output.stderr.is_empty(), "stderr should be empty");
}

#[test]
fn cli_validate_rejects_malformed_fixture_with_error() {
    let output = Command::new(lrsync_bin())
        .arg("validate")
        .arg(fixture_path("malformed/extension_bad_vendor.lrsync"))
        .output()
        .expect("validate command runs");
    let stderr = String::from_utf8(output.stderr).expect("stderr is utf8");

    assert!(!output.status.success(), "status should fail");
    assert!(output.stdout.is_empty(), "stdout should be empty");
    assert!(
        stderr.contains("E_NAMESPACE"),
        "unexpected stderr: {stderr}"
    );
}

#[test]
fn cli_validates_seams_of_dreams_example() {
    let output = Command::new(lrsync_bin())
        .arg("validate")
        .arg(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../spec/examples/seams-of-dreams.lrsync"),
        )
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
}

#[test]
fn future_warning_and_strict_exit() {
    for (command, fixture) in ["validate", "canonicalize"].into_iter().flat_map(|c| {
        [
            "forward/v9_unknown_statement.lrsync",
            "forward/v9_quoted_statement.lrsync",
            "forward/v2_phase_neutral.lrsync",
            "forward/v2_cjk_boundaries.lrsync",
            "forward/v2_cjk_words.lrsync",
        ]
        .map(|f| (c, f))
    }) {
        let path = fixture_path(fixture);
        let output = Command::new(lrsync_bin())
            .args([command])
            .arg(&path)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("warning: W_FORWARD_CONTENT"));
        if command == "canonicalize" {
            assert_eq!(output.stdout, std::fs::read(&path).unwrap());
        }
        let strict = Command::new(lrsync_bin())
            .args([command, "--strict"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(!strict.status.success());
    }
}

#[test]
fn all_known_future_document_canonicalizes_with_its_header_in_strict_mode() {
    let input = include_str!("../fixtures/forward/v2_all_known.lrsync");
    let presentation = input.replace("meta words \"2\"\n", "# Count derives from known lyrics\n");
    let document = lrsync_core::parse(&presentation).unwrap();
    assert!(document.warnings().is_empty());
    assert!(document.check_strict().is_ok());
    assert_eq!(lrsync_core::canonicalize(&document), input);
    let output = Command::new(lrsync_bin())
        .args(["validate", "--strict"])
        .arg(fixture_path("forward/v2_all_known.lrsync"))
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
}

#[test]
fn undeclared_cjk_canonicalizes_as_one_word_without_warning() {
    let output = Command::new(lrsync_bin())
        .args(["canonicalize", "--strict"])
        .arg(fixture_path("normalization/v2_cjk_undeclared.input.lrsync"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    assert_eq!(
        output.stdout,
        include_bytes!("../fixtures/normalization/v2_cjk_undeclared.expected.lrsync")
    );
}

#[test]
fn forward_cjk_relaxations_require_an_unknown_statement() {
    for (source, expected) in [
        (
            include_str!("../fixtures/malformed/v2_cjk_boundaries_undeclared.lrsync"),
            "E_BOUNDARIES at 4:9",
        ),
        (
            include_str!("../fixtures/malformed/v2_cjk_words_undeclared.lrsync"),
            "E_WORDS_ASSERTION at 1:1",
        ),
    ] {
        assert_eq!(
            lrsync_core::parse(source).unwrap_err().to_string(),
            expected
        );
        let token_only = format!("{source}expr l1 +future\n");
        assert_eq!(
            lrsync_core::parse(&token_only).unwrap_err().to_string(),
            expected
        );
    }
}

#[test]
fn forward_words_include_the_source_metadata() {
    let document =
        lrsync_core::parse(include_str!("../fixtures/forward/v2_phase_neutral.lrsync")).unwrap();
    let view: serde_json::Value = serde_json::from_str(&lrsync_core::words(&document)).unwrap();
    assert_eq!(
        view["meta"],
        serde_json::json!([
            {"key": "title", "value": "Mottle"},
            {"key": "agent", "value": "Lio"},
            {"key": "words", "value": "4"}
        ])
    );
}

#[test]
fn cadence_cli_reports_tsv_json_and_no_map() {
    let binary = lrsync_bin();
    let pickup = fixture_path("canonical/tempo_pickup.lrsync");
    let output = Command::new(binary)
        .args(["cadence", "--division", "4"])
        .arg(&pickup)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"l1.1\tlead\t0\t13\t0\n");

    let output = Command::new(binary)
        .args(["cadence", "--json"])
        .arg(&pickup)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "{\"hasTempoMap\":true,\"rows\":[{\"pointer\":\"l1.1\",\"layer\":\"lead\",\"bar\":0,\"step\":13,\"offset\":0}]}\n"
    );

    for (flags, expected) in [
        (&[][..], "No tempo map.\n"),
        (&["--json"][..], "{\"hasTempoMap\":false,\"rows\":[]}\n"),
    ] {
        let output = Command::new(binary)
            .arg("cadence")
            .args(flags)
            .arg(fixture_path("canonical/minimal.lrsync"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert_eq!(output.stdout, expected.as_bytes());
    }
}

#[test]
fn cadence_cli_rejects_invalid_divisions_and_fractional_bar_steps() {
    let path = fixture_path("canonical/tempo_cadence_meter.lrsync");
    for (division, expected) in [
        (
            "3",
            "error: E_CADENCE_METER at 5:18: division 3 produces fractional steps per bar\n",
        ),
        (
            "5",
            "error: E_CADENCE_DIVISION at 1:1: division must be 1, 2, 3, 4, 6, 8 or 12\n",
        ),
    ] {
        let output = Command::new(lrsync_bin())
            .args(["cadence", "--division", division])
            .arg(&path)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert_eq!(output.stderr, expected.as_bytes());
    }
}
