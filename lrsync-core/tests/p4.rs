use lrsync_core::{canonicalize, from_json_projection, parse, to_json_projection};
#[test]
fn extension_slice_errors_match_other_contexts() {
    let base = "lrsync v1\nsection v\nl1 000000..001000 \"aa\"\n";
    for declarations in ["", "slices l1.1 \"a\" \"a\"\n"] {
        for (ptr, code) in [
            ("l1.1.3", "E_SLICE"),
            ("l1.1.0", "E_POINTER"),
            ("l1.1.01", "E_POINTER"),
        ] {
            for row in [
                format!("x-a {ptr} \"p\""),
                format!("expr {ptr} +soft"),
                format!("rel rhyme r {ptr} l1"),
            ] {
                assert_eq!(
                    parse(&format!("{base}{declarations}{row}\n"))
                        .unwrap_err()
                        .code,
                    code,
                    "{row}"
                );
            }
        }
    }
}
#[test]
fn expression_identity_keeps_grains_owners_and_span_endpoints_distinct() {
    let base = "lrsync v1\nsection v\nl1 000000..001000 \"abcd ef\"\nl2 000000..001000 \"abcd ef\"\nslices l1.1 \"a\" \"b\" \"c\" \"d\"\nslices l1.2 \"e\" \"f\"\n";
    let targets = [
        "v",
        "l1",
        "l2",
        "l1.1",
        "l2.1",
        "l1.1..l1.2",
        "l1.1.1",
        "l1.1.1..l1.1.2",
        "l1.1.1..l1.1.3",
        "l1.1.1..l1.2.1",
        "l1.1.1..l1.2.2",
    ];
    let rows: String = targets
        .iter()
        .map(|p| format!("expr {p} +soft\n"))
        .collect();
    assert!(parse(&format!("{base}{rows}")).is_ok());
    for target in targets {
        assert_eq!(
            parse(&format!("{base}{rows}expr {target} +fade\n"))
                .unwrap_err()
                .code,
            "E_EXPR_TARGET",
            "{target}"
        );
    }
}
#[test]
fn decoded_parts_self_check() {
    let text = "lrsync v1\nsection verse\nl1 000000..001000 \"e\\u{301}🦋\"\nslices l1.1 \"e\\u{301}\" \"🦋\"\nsync l1 1.2:000200..000300\nexpr l1.1.1 +stretch\nrel rhyme r l1.1.1 l1.1.2\n";
    let d = parse(text).unwrap();
    let c = canonicalize(&d);
    assert_eq!(
        canonicalize(&from_json_projection(&to_json_projection(&d).unwrap()).unwrap()),
        c
    );
    assert_eq!(
        parse(&text.replace("e\\u{301}🦋", "a\\u{301}🦋"))
            .unwrap_err()
            .code,
        "E_SLICE"
    );
}
#[test]
fn endpoint_declarations_and_cross_line_spans() {
    let base = "lrsync v1\nsection verse\nl1 000000..001000 \"aa bb cc\"\nl2 000000..001000 \"dd\"\nslices l1.1 \"a\" \"a\"\nslices l1.3 \"c\" \"c\"\nslices l2.1 \"d\" \"d\"\n";
    for row in [
        "expr l1.1.2..l1.3.1 +stretch",
        "rel rhyme r l1.1.2..l2.1.1 l1.3.1",
    ] {
        assert!(parse(&format!("{base}{row}\n")).is_ok());
    }
    for ptr in ["l1.1.2..l1.3", "l2.1.1..l1.1.2"] {
        assert_eq!(
            parse(&format!("{base}expr {ptr} +soft\n"))
                .unwrap_err()
                .code,
            "E_SPAN"
        );
    }
}
#[test]
fn declaration_order_and_phase() {
    let base = "lrsync v1\nsection v\nl1 000000..001000 \"aa bb\"\n";
    for (rows, code) in [
        ("slices l1.2 \"bb\"\nslices l1.1 \"a\" \"a\"\n", "E_SLICE"),
        ("x-a \"\"\nslices l1.1 \"a\" \"a\"\n", "E_PHASE"),
        (
            "slices l1.1 \"a\" \"a\"\nl2 000000..001000 \"cc\"\n",
            "E_PHASE",
        ),
        ("slices l1.1 \"\" \"aa\"\n", "E_SLICE"),
    ] {
        assert_eq!(parse(&format!("{base}{rows}")).unwrap_err().code, code);
    }
}
#[test]
fn slice_order_uses_start_then_length() {
    let d=parse("lrsync v1\nsection verse\nl1 000000..001000 \"abcd\"\nslices l1.1 \"a\" \"b\" \"c\" \"d\"\nexpr l1.1.3 +soft l1.1.2..l1.1.4 +stretch l1.1.1 +impact\n").unwrap();
    assert!(
        canonicalize(&d).ends_with("expr l1.1.1 +impact l1.1.2..l1.1.4 +stretch l1.1.3 +soft\n")
    );
}
#[test]
fn worked_fence_is_identical_to_specimen() {
    let spec = include_str!("../../spec/v1.md");
    let specimen = include_str!("../../spec/examples/seams-of-dreams.lrsync");
    assert!(spec
        .split("```lrsync\n")
        .skip(1)
        .any(|s| s.split("```").next() == Some(specimen)));
}

#[test]
fn json_parts_are_values_not_times() {
    for parts in ["[]", "[0]", "[null]", "[\"\"]", "[false]", "[{}]"] {
        let input = format!(
            r#"{{"$schema":"https://lrsync.studio/spec/lrsync-v1.schema.json","version":"1","meta":[],"rows":[{{"kind":"section","id":"v"}},{{"kind":"line","label":"l1","start":0,"end":1,"text":"a"}},{{"kind":"slices","target":"l1.1","parts":{parts}}}]}}"#
        );
        assert_eq!(
            from_json_projection(&input).unwrap_err().0.code,
            "E_JSON_VALUE"
        );
    }
}

#[test]
fn diagnostic_positions() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/malformed");
    for entry in std::fs::read_dir(&root).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|s| s.to_str()) != Some("code") {
            continue;
        }
        if !path
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("slice_diag_")
        {
            continue;
        }
        let input = std::fs::read_to_string(path.with_extension("lrsync")).unwrap();
        let e = parse(&input).unwrap_err();
        let pos = std::fs::read_to_string(&path).unwrap();
        assert_eq!(e.to_string(), pos.trim(), "{}: {e}", path.display());
    }
}
#[test]
fn relation_ties_have_one_canonical_form() {
    let base = "lrsync v1\nsection v\nl1 000000..000001 \"a b\"\n";
    let a = "rel rhyme a l1.1 l1.2\n";
    let z = "rel rhyme z l1.1 l1.2\n";
    let canonical = canonicalize(&parse(&format!("{base}{a}{z}")).unwrap());
    assert_eq!(
        canonical,
        canonicalize(&parse(&format!("{base}{z}{a}")).unwrap())
    );
}
#[test]
fn schema_parts_reject_banned_scalars() {
    let mut schemas = boon::Schemas::new();
    let index = boon::Compiler::new()
        .compile(
            &format!(
                "{}/../spec/lrsync-v1.schema.json",
                env!("CARGO_MANIFEST_DIR")
            ),
            &mut schemas,
        )
        .unwrap();
    for c in ['\u{7}', '\u{2028}', '\u{feff}', '\u{fdd0}', '\u{1fffe}'] {
        let input = serde_json::json!({"$schema":"https://lrsync.studio/spec/lrsync-v1.schema.json","version":"1","meta":[],"rows":[{"kind":"slices","target":"l1.1","parts":["a",c.to_string()]}]});
        assert!(schemas.validate(&input, index).is_err());
        assert!(from_json_projection(&input.to_string()).is_err());
    }
}
