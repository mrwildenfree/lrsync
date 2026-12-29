use boon::{Compiler, Schemas};
use lrsync_core::{canonicalize, from_json_projection, parse, to_json_projection};
use serde_json::Value;
use std::{fs, path::PathBuf};
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn validator() -> (Schemas, boon::SchemaIndex) {
    let mut schemas = Schemas::new();
    let index = Compiler::new()
        .compile(
            root()
                .join("../spec/lrsync-v1.schema.json")
                .to_str()
                .unwrap(),
            &mut schemas,
        )
        .unwrap();
    (schemas, index)
}

#[test]
fn untimed_line_schema_and_import_require_range_members_as_a_pair() {
    let (schemas, index) = validator();
    let d = parse("lrsync v1\nsection s1\nl1 \"ziv\"\n").unwrap();
    let projection = to_json_projection(&d).unwrap();
    let value: Value = serde_json::from_str(&projection).unwrap();
    schemas.validate(&value, index).unwrap();
    assert!(from_json_projection(&projection).is_ok());

    for (fields, code) in [
        (serde_json::json!({"start": 0}), "E_JSON_MISSING"),
        (serde_json::json!({"end": 0}), "E_JSON_MISSING"),
        (serde_json::json!({"kept": true}), "E_JSON_VALUE"),
        (serde_json::json!({"confidence": ".75"}), "E_JSON_VALUE"),
        (serde_json::json!({"start": null, "end": 0}), "E_JSON_TIME"),
        (serde_json::json!({"start": 0, "end": null}), "E_JSON_TIME"),
    ] {
        let mut invalid = value.clone();
        invalid["rows"][1]
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        assert!(schemas.validate(&invalid, index).is_err(), "{invalid}");
        let source = invalid.to_string();
        let error = from_json_projection(&source).unwrap_err().0;
        assert_eq!(error.code, code, "{invalid}");
        let rows = source.find(r#""rows":["#).unwrap();
        let row = rows + source[rows..].find("},{").unwrap() + 2;
        let at = match code {
            "E_JSON_MISSING" => row,
            "E_JSON_VALUE" if fields.get("kept").is_some() => {
                row + source[row..].find("true").unwrap()
            }
            "E_JSON_VALUE" => row + source[row..].find(r#"".75""#).unwrap(),
            _ => row + source[row..].find("null").unwrap(),
        };
        assert_eq!((error.line, error.column), (1, at + 1));
    }
}

#[test]
fn every_valid_fixture_has_schema_valid_closed_projection() {
    let (schemas, index) = validator();
    for class in ["canonical", "normalization", "preservation", "forward"] {
        for entry in fs::read_dir(root().join("fixtures").join(class)).unwrap() {
            let p = entry.unwrap().path();
            if p.extension().is_none_or(|s| s != "lrsync") {
                continue;
            }
            let input = fs::read_to_string(&p).unwrap();
            let d = parse(&input).unwrap();
            let json = to_json_projection(&d).unwrap();
            let value: Value = serde_json::from_str(&json).unwrap();
            schemas
                .validate(&value, index)
                .unwrap_or_else(|e| panic!("{}: {e:#}", p.display()));
            let imported = from_json_projection(&json).unwrap();
            assert_eq!(canonicalize(&imported), canonicalize(&d), "{}", p.display());
            assert_eq!(
                to_json_projection(&imported).unwrap(),
                json,
                "{}",
                p.display()
            );
        }
    }
}
#[test]
fn json_corpus_validation_and_import_agree() {
    let (schemas, index) = validator();
    for entry in fs::read_dir(root().join("fixtures/json")).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().is_none_or(|s| s != "json") {
            continue;
        }
        let input = fs::read_to_string(&p).unwrap();
        let value: Value = serde_json::from_str(&input).unwrap();
        schemas
            .validate(&value, index)
            .unwrap_or_else(|e| panic!("{}: {e:#}", p.display()));
        let d = from_json_projection(&input).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let json = to_json_projection(&d).unwrap();
        assert_eq!(
            to_json_projection(&from_json_projection(&json).unwrap()).unwrap(),
            json
        );
    }
    for entry in fs::read_dir(root().join("fixtures/json-malformed")).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().is_none_or(|s| s != "json") {
            continue;
        }
        let input = fs::read_to_string(&p).unwrap();
        if p.file_stem().unwrap() == "slice_overlap" {
            let d = from_json_projection(&input).expect("timing warning is accepted");
            assert_eq!(d.warnings().len(), 1);
            assert_eq!(d.check_strict().unwrap_err().code, "E_SYNC_OVERLAP");
            let value: Value = serde_json::from_str(&input).unwrap();
            schemas
                .validate(&value, index)
                .expect("warning shape remains valid");
            continue;
        }
        let e = from_json_projection(&input).expect_err(&p.display().to_string());
        assert_eq!(
            e.0.code,
            fs::read_to_string(p.with_extension("code")).unwrap().trim(),
            "{}: {e}",
            p.display()
        );
        assert!(e.0.line > 0 && e.0.column > 0);
        // Reference/count/timing semantics are intentionally core-only.
        let semantic_only = [
            "min_reader_unmet",
            "tempo_duplicate",
            "stage_duplicate",
            "stage_unresolved",
            "slice_count",
            "slice_duplicate",
            "slice_incomplete",
            "slice_order",
            "slice_outside_word",
            "slice_overlap",
            "slice_undeclared",
            "slice_word_mix",
        ]
        .contains(&p.file_stem().unwrap().to_str().unwrap());
        if semantic_only {
            let value: Value = serde_json::from_str(&input).unwrap();
            schemas
                .validate(&value, index)
                .expect("semantic failure remains schema-valid");
            continue;
        }
        // JSON Schema receives a parsed object and cannot observe duplicate keys.
        if p.file_stem().unwrap() == "duplicate_key" {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<Value>(&input) {
            assert!(
                schemas.validate(&value, index).is_err(),
                "{} accepted by schema",
                p.display()
            );
        } // Raw controls fail JSON parsing before schema evaluation.
    }
}
#[test]
fn vocabulary_is_byte_identical_to_registry() {
    let source = fs::read_to_string(root().join("src/lib.rs")).unwrap();
    let schema: Value = serde_json::from_str(
        &fs::read_to_string(root().join("../spec/lrsync-v1.schema.json")).unwrap(),
    )
    .unwrap();
    for (constant, def, count) in [
        ("EXPRESSION_PROFILES", "expressionProfileToken", 11),
        ("EXPRESSION_MODES", "expressionModeToken", 26),
    ] {
        let registry = source
            .split(&format!("const {constant}: &[&str] = &["))
            .nth(1)
            .unwrap()
            .split("]; ")
            .next()
            .unwrap()
            .split("];")
            .next()
            .unwrap();
        let tokens: Vec<&str> = registry
            .lines()
            .filter_map(|s| {
                s.trim()
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix("\","))
            })
            .collect();
        assert_eq!(tokens.len(), count);
        assert_eq!(serde_json::json!(tokens), schema["$defs"][def]["enum"]);
    }
}
#[test]
fn json_positions_and_escape_rejections() {
    assert_eq!(
        from_json_projection("{\n \"version\":\"1\",\n \"version\":\"1\"}")
            .unwrap_err()
            .to_string(),
        "E_JSON_DUPLICATE at 3:2"
    );
    for value in [
        r#""\uD800""#,
        r#""\uDC00""#,
        r#""\uD800\u0041""#,
        r#""\u{202E}""#,
    ] {
        assert_eq!(
            from_json_projection(&format!("{{\"version\":{value}}}"))
                .unwrap_err()
                .0
                .code,
            "E_JSON_ESCAPE"
        );
    }
}

#[test]
fn json_reader_adversarial_cases_and_standard_escapes() {
    let input = fs::read_to_string(root().join("fixtures/json/minimal.json")).unwrap();
    let alternate = input
        .replace("Hello world", r"\u0048ello \/ \uD83D\uDE00")
        .replace("\"2\"", "\"3\"");
    let d = from_json_projection(&format!(" \r\n\t{alternate} \t\n")).unwrap();
    assert!(canonicalize(&d).contains("Hello / 😀"));
    let bidi = input.replace("Hello world", r"Hello \u202Eworld");
    let d = from_json_projection(&bidi).unwrap();
    assert!(canonicalize(&d).contains(r"\u{202E}"));
    assert!(to_json_projection(&d).unwrap().contains(r"\u202E"));
    assert!(!to_json_projection(&d).unwrap().contains(r"\u{202E}"));
    for escaped in [
        r"\b",
        r"\f",
        r"\r",
        r"\t",
        r"\u0000",
        r"\u0085",
        r"\u2028",
        r"\uFEFF",
        r"\uFDD0",
        r"\uDBFF\uDFFF",
    ] {
        let bad = input.replace("Hello world", escaped);
        assert_eq!(
            from_json_projection(&bad).unwrap_err().0.code,
            "E_JSON_SCALAR",
            "{escaped}"
        );
    }
    for time in [
        "-0",
        "-1",
        "0.0",
        "0e0",
        "9999999999",
        "18446744073709551616",
    ] {
        assert_eq!(
            from_json_projection(&input.replace("\"start\":0", &format!("\"start\":{time}")))
                .unwrap_err()
                .0
                .code,
            "E_JSON_TIME"
        );
    }
    let duplicate = input.replace("\"start\":0", r#""start":0,"\u0073tart":0"#);
    assert_eq!(
        from_json_projection(&duplicate).unwrap_err().0.code,
        "E_JSON_DUPLICATE"
    );
    for bad in [
        input.replace("\"start\":0", "\"start\":00"),
        format!("{input} false"),
        input.replace("Hello world", "Hello\u{202e}world"),
    ] {
        assert!(from_json_projection(&bad).is_err());
    }
    // Canonical JSON can be larger than the DSL byte budget; import must retain closure.
    let large = format!(
        "lrsync v9\nsection verse\nl1 000000..000000 \"a\"\nzap future\n{}",
        "\n".repeat(45000)
    );
    let d = parse(&large).unwrap();
    let json = to_json_projection(&d).unwrap();
    assert!(json.len() > 1_048_576);
    assert_eq!(canonicalize(&from_json_projection(&json).unwrap()), large);
    // Every prefix and a deterministic arbitrary-string sample must fail without panic.
    for i in input.char_indices().map(|(i, _)| i) {
        let _ = from_json_projection(&input[..i]);
    }
    let mut seed = 13u64;
    for _ in 0..12000 {
        let mut s = String::new();
        for _ in 0..(seed % 90) {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            s.push(char::from_u32((seed >> 32) as u32 % 0x110000).unwrap_or('x'));
        }
        let _ = from_json_projection(&s);
        seed = seed.wrapping_add(1);
    }
}

#[test]
fn reconstructed_and_canonical_payload_limits_keep_their_code() {
    let mut rows = vec![serde_json::json!({"kind":"section","id":"verse"})];
    for i in 1..=72 {
        rows.push(serde_json::json!({"kind":"line","label":format!("l{i}"),"start":0,"end":0,"text":"a".repeat(15000)}));
    }
    let json = serde_json::json!({"$schema":"https://lrsync.studio/spec/lrsync-v1.schema.json","version":"1","meta":[],"rows":rows}).to_string();
    let e = from_json_projection(&json).unwrap_err();
    assert_eq!(e.to_string(), "E_PAYLOAD_LIMIT at 1:1");
}

#[test]
fn voice_schema_accepts_baseline_projection() {
    let (schemas, index) = validator();
    let source = include_str!("../fixtures/canonical/voice_call_response.lrsync");
    let projection: Value =
        serde_json::from_str(&to_json_projection(&parse(source).unwrap()).unwrap()).unwrap();
    assert_eq!(projection["version"], "1");
    schemas.validate(&projection, index).unwrap();
    let mut invalid = projection;
    let voice = invalid["rows"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|r| r["kind"] == "voice")
        .unwrap();
    voice["targets"] = serde_json::json!(["l1.1.1"]);
    assert!(schemas.validate(&invalid, index).is_err());
}
