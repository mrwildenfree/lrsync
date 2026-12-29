use lrsync_core::{canonicalize, from_json_projection, parse, retime, to_json_projection, words};
use serde_json::{json, Value};

const BASE: &str = "lrsync v1\nmeta words \"2\"\nsection verse\nl1 000000..001000 \"Bend wire\"\n";

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/fixtures/canonical/voice_{name}.lrsync",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn view(dsl: &str) -> Value {
    serde_json::from_str(&words(&parse(dsl).unwrap())).unwrap()
}

fn covers(ranges: &Value, index: usize) -> bool {
    ranges.as_array().unwrap().iter().any(|range| {
        range[0].as_u64().unwrap() <= index as u64 && (index as u64) < range[1].as_u64().unwrap()
    })
}

fn credits(view: &Value, index: usize) -> Vec<&str> {
    view["voiceCredits"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|voice| covers(&voice["text"], index))
        .map(|voice| voice["id"].as_str().unwrap())
        .collect()
}

fn justify(view: &Value, index: usize) -> Option<&str> {
    view["lineJustify"]
        .as_array()
        .unwrap()
        .iter()
        .find(|intent| covers(&intent["lines"], index))
        .map(|intent| intent["token"].as_str().unwrap())
}

fn roundtrip(source: &str, expected: &str) {
    let d = parse(source).unwrap();
    assert_eq!(canonicalize(&d), expected);
    let projection = to_json_projection(&d).unwrap();
    let imported = from_json_projection(&projection).unwrap();
    assert_eq!(canonicalize(&imported), expected);
    assert_eq!(canonicalize(&parse(expected).unwrap()), expected);
    assert_eq!(to_json_projection(&imported).unwrap(), projection);
    assert_eq!(words(&d), words(&imported));
}

#[test]
fn fixtures_a_to_h_are_canonical_and_lossless() {
    for name in [
        "a",
        "b",
        "c",
        "c_fallback",
        "d",
        "e",
        "f",
        "g",
        "h",
        "call_response",
    ] {
        let source = fixture(name);
        parse(&source).unwrap().check_strict().unwrap();
        roundtrip(&source, &source);
    }
    let a = view(&fixture("a"));
    assert_eq!(credits(&a, 0), ["ana"]);
    assert_eq!(credits(&a, 2), ["ben"]);
    assert_eq!(a["lines"][0]["roleVoice"], Value::Null);
    assert_eq!(a["lines"][1]["roleVoice"], 1);
    assert_eq!(justify(&a, 0), Some("~justify(center)"));
    assert_eq!(a["styleGroups"][3]["id"], "ben");
    assert_eq!(justify(&a, 1), Some("~justify(left)"));

    let b = view(&fixture("b"));
    for i in 0..3 {
        assert_eq!(credits(&b, i), ["ana", "ben", "cy"]);
    }
    assert_eq!(b["lines"][0]["roleVoice"], Value::Null);

    let c = view(&fixture("c"));
    assert!(credits(&c, 0).is_empty());
    assert!(credits(&c, 1).is_empty());
    assert_eq!(credits(&c, 2), ["ben"]);
    assert_eq!(c["lines"][0]["words"][2]["layer"], "parallel");
    assert_eq!(c["fallbackVoice"], Value::Null);
    let c = view(&fixture("c_fallback"));
    assert_eq!(c["fallbackVoice"], "ana");
    assert_eq!(justify(&c, 0), Some("~justify(left)"));
    assert!(credits(&c, 0).is_empty());
    assert_eq!(c["lines"][0]["roleVoice"], Value::Null);

    let d = view(&fixture("d"));
    assert_eq!(credits(&d, 0), ["ana"]);
    assert_eq!(credits(&d, 3), ["ana", "ben"]);
    assert_eq!(credits(&d, 6), ["ben"]);

    let e = view(&fixture("e"));
    for (i, id) in ["ana", "ben", "cy", "dee", "eli", "flo", "gia"]
        .into_iter()
        .enumerate()
    {
        assert_eq!(credits(&e, i * 2), [id]);
        assert_eq!(e["voices"][i]["id"], id);
        assert_eq!(
            e["voices"][i]["role"],
            if i == 0 { "primary" } else { "feature" }
        );
    }

    let f = view(&fixture("f"));
    assert_eq!(f["meta"][1]["key"], "agent");
    assert_eq!(f["voices"][0]["id"], "ana");
    assert_eq!(credits(&f, 0), ["ben"]);
    assert_eq!(credits(&f, 2), ["ana"]);

    let g = view(&fixture("g"));
    assert_eq!(g["voices"][0]["members"], json!(["ben", "ana"]));
    assert_eq!(g["fallbackVoice"], "duo");
    for i in 0..9 {
        assert!(credits(&g, i).is_empty());
    }
    for (i, id) in ["ben", "zee", "ben", "nia", "ben", "ana"]
        .into_iter()
        .enumerate()
    {
        assert_eq!(credits(&g, 9 + i * 3), [id]);
    }

    let h = view(&fixture("h"));
    assert_eq!(credits(&h, 2), ["ana"]);
    assert_eq!(credits(&h, 3), ["ana", "ben", "cy"]);
    assert_eq!(credits(&h, 7), ["ana"]);
    assert_eq!(credits(&h, 8), ["ana", "ben", "cy", "dee"]);
    assert_eq!(h["lines"][0]["roleVoice"], 0);
    assert_eq!(h["lines"][1]["roleVoice"], Value::Null);
    assert_eq!(h["lines"][2]["roleVoice"], Value::Null);
}

#[test]
fn call_response_preserves_target_order_and_leaves_styling_to_each_part() {
    let source = fixture("call_response");
    let linked = view(&source);
    let unlinked = source
        .lines()
        .filter(|r| !r.starts_with("rel "))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let unlinked = view(&unlinked);
    assert_eq!(
        linked["callResponses"][0]["targets"],
        json!(["l1.1", "l2.2", "l1.2"])
    );
    assert_eq!(
        linked["callResponses"][1]["targets"],
        json!(["l2.1", "l2.2"])
    );
    for key in [
        "lines",
        "styleGroups",
        "lineJustify",
        "localIntents",
        "voiceCredits",
    ] {
        assert_eq!(linked[key], unlinked[key], "{key}");
    }
    assert_eq!(justify(&linked, 0), Some("~justify(left)"));
    assert_eq!(justify(&linked, 1), Some("~justify(center)"));
    assert_eq!(
        linked["localIntents"][1],
        json!({"target":"l2.1","tokens":["~justify(right)"]})
    );
    assert_eq!(linked["lines"][1]["roleVoice"], Value::Null);
    let duplicate = source + "rel rhyme across l1 l2\n";
    assert_eq!(parse(&duplicate).unwrap_err().code, "E_REL_ID");
}

#[test]
fn separate_call_and_response_lines_keep_their_own_role_and_intent() {
    let source = BASE.replace("meta words \"2\"\n", "")
        + concat!(
            "l2 001000..002000 \"Tavi keli\"\n",
            "expr l1 +call\nexpr l2 +response ~justify(center)\n",
            "rel call-response answer l1 l2\n",
            "voice ana primary \"Ana Vale\" l1 ~justify(left)\n",
            "voice ben feature \"Ben Oduya\" l2 ~justify(right)\n",
        );
    let v = view(&source);
    assert_eq!(v["lines"][0]["roleVoice"], 0);
    assert_eq!(v["lines"][1]["roleVoice"], 1);
    assert_eq!(justify(&v, 0), Some("~justify(left)"));
    assert_eq!(justify(&v, 1), Some("~justify(center)"));
    assert_eq!(v["callResponses"][0]["targets"], json!(["l1", "l2"]));
}

#[test]
fn typed_group_ids_and_multiple_membership_preserve_attribution() {
    let source = BASE.to_owned()
        + concat!(
            "expr verse ~justify(center)\n",
            "voice verse primary \"Duo Kelan\" voice act voice ana l1.2 ~justify(right)\n",
            "voice act vocalist \"Act Tavi\" voice ana\n",
            r#"voice ana feature "Ana Va\u{00006C}e ~ v́\"" l1.1 l1.1"#,
            "\n",
            "stage verse l1 ~justify(left)\n",
            "group-order stage verse section verse voice verse\n",
        );
    let v = view(&source);
    assert_eq!(credits(&v, 0), ["ana"]);
    assert_eq!(credits(&v, 1), ["verse"]);
    assert_eq!(v["voices"][2]["name"], "Ana Vale ~ v\u{0301}\"");
    assert_eq!(v["voices"][2]["targets"], json!(["l1.1", "l1.1"]));
    assert_eq!(v["styleGroups"][2]["text"], json!([[0, 2]]));
    assert_eq!(justify(&v, 0), Some("~justify(right)"));
    let doc = parse(&source).unwrap();
    doc.check_strict().unwrap();
    let canonical = canonicalize(&doc);
    assert!(canonical.contains(r#""Ana Vale ~ v́\"""#));
    roundtrip(&source, &canonical);
}

#[test]
fn separate_parallel_slice_marks_leave_the_word_in_the_lead_layer() {
    let source = concat!(
        "lrsync v1\nsection verse\nl1 000000..001000 \"vefa\"\n",
        "slices l1.1 \"ve\" \"fa\"\n",
        "sync l1 1:000000..001000\n",
        "expr l1.1.1 +adlib l1.1.2 +backing\n",
        "voice ana feature \"Ana Vale\" l1.1 ~justify(left)\n",
    );
    let v = view(source);
    assert_eq!(v["lines"][0]["words"][0]["layer"], "lead");
    assert_eq!(v["lines"][0]["roleVoice"], 0);
    assert_eq!(justify(&v, 0), Some("~justify(left)"));
    assert_eq!(v["voiceCredits"][0]["text"], json!([[0, 2]]));
}

#[test]
fn voices_are_known_in_baseline() {
    let baseline = fixture("call_response");
    assert!(baseline.starts_with("lrsync v1\n"));
    let document = parse(&baseline).unwrap();
    document.check_strict().unwrap();
    assert!(!document.has_forward_content());
    roundtrip(&baseline, &baseline);
    let view = view(&baseline);
    assert_eq!(view["voices"][0]["kind"], "voice");
    assert_eq!(view["groupOrder"]["kind"], "group-order");
    assert_eq!(view["callResponses"][0]["relation"], "call-response");
    assert_eq!(
        parse(&(baseline + "chant \"vefa\"\n")).unwrap_err().code,
        "E_UNKNOWN_STATEMENT"
    );
}

#[test]
fn baseline_words_exposes_portable_styling_with_an_implicit_voice() {
    let opaque_intents = BASE.to_owned() + "expr verse ~shade\nstage focus l1 ~shade\n";
    parse(&opaque_intents).unwrap().check_strict().unwrap();
    assert!(view(&opaque_intents).get("voices").is_none());

    let linked = opaque_intents.clone() + "rel call-response answer l1.1 l1.2\n";
    parse(&linked).unwrap().check_strict().unwrap();
    let mut linked_view = view(&linked);
    assert_eq!(
        linked_view["callResponses"][0]["targets"],
        json!(["l1.1", "l1.2"])
    );
    linked_view.as_object_mut().unwrap().remove("callResponses");
    assert_eq!(linked_view, view(&opaque_intents));

    let ordered = opaque_intents + "group-order section verse stage focus\n";
    parse(&ordered).unwrap().check_strict().unwrap();
    assert_eq!(view(&ordered)["styleGroups"].as_array().unwrap().len(), 2);

    let styled = BASE.to_owned() + "stage focus l1 ~justify(center)\n";
    let view = view(&styled);
    assert_eq!(view["voices"], json!([]));
    assert!(view.get("fallbackVoice").is_none());
    assert_eq!(justify(&view, 0), Some("~justify(center)"));
}

#[test]
fn voice_keywords_are_reserved_in_baseline_and_vendors_are_independent() {
    let cases = [
        (
            "meta voice \"A\"\nsection verse\nl1 000000..000000 \"vefa\"\n",
            "E_IDENTIFIER at 2:6",
        ),
        (
            "section group-order\nl1 000000..000000 \"vefa\"\n",
            "E_IDENTIFIER at 2:9",
        ),
        (
            "section verse\nl1 000000..000000 \"vefa\"\nstage voice l1\n",
            "E_IDENTIFIER at 4:7",
        ),
        (
            "section verse\nl1 000000..000000 \"vefa\"\nrel rhyme group-order l1 l1.1\n",
            "E_IDENTIFIER at 4:11",
        ),
        (
            "section verse\nl1 000000..000000 \"vefa\"\nexpr l1 ~voice\n",
            "E_IDENTIFIER at 4:9",
        ),
        (
            "section verse\nl1 000000..000000 \"vefa\"\nexpr l1 ~glow(group-order)\n",
            "E_IDENTIFIER at 4:9",
        ),
        (
            "section verse\nl1 000000..000000 \"vefa\"\nexpr l1 ~x-lex:voice\n",
            "E_NAMESPACE at 4:9",
        ),
    ];
    for (rows, error) in cases {
        assert_eq!(
            parse(&format!("lrsync v1\n{rows}"))
                .unwrap_err()
                .to_string(),
            error
        );
    }
    parse(&(BASE.to_owned() + "expr l1 ~x-voice:glow\nx-group-order \"vefa\"\n")).unwrap();
}

#[test]
fn diagnostics_have_exact_scalar_positions_and_strict_behavior() {
    let root = format!("{}/fixtures/malformed", env!("CARGO_MANIFEST_DIR"));
    let paths: Vec<_> = std::fs::read_dir(root)
        .unwrap()
        .map(|p| p.unwrap().path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "lrsync")
                && p.file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .starts_with("voice_")
        })
        .collect();
    assert_eq!(paths.len(), 12);
    for path in paths {
        let source = std::fs::read_to_string(&path).unwrap();
        let expected = std::fs::read_to_string(path.with_extension("code")).unwrap();
        let result = parse(&source);
        if expected.starts_with("W_") {
            assert!(result.is_ok());
        }
        assert_eq!(
            result
                .and_then(|d| d.check_strict())
                .unwrap_err()
                .to_string(),
            expected.trim()
        );
    }
    for (row, error) in [
        ("voice ana# role\n", "E_VOICE_ROLE at 5:16"),
        ("voice ana primary \"\\n\"\n", "E_VOICE_NAME at 5:19"),
        (
            "voice ana primary \"Å🌙\" voice ana\n",
            "E_VOICE_CYCLE at 5:30",
        ),
        ("group-order voice# id\n", "E_IDENTIFIER at 5:22"),
    ] {
        assert_eq!(
            parse(&format!("{BASE}{row}")).unwrap_err().to_string(),
            error
        );
    }
}

#[test]
fn group_work_limit_has_a_deterministic_position() {
    let mut source = String::from("lrsync v1\nsection verse\n");
    for i in 1..=1000 {
        source.push_str(&format!("l{i} 000000..000000 \"vefa\"\n"));
    }
    for i in 0..=131 {
        source.push_str(&format!(
            "voice v{i} feature \"Ana Vale\" verse ~justify(left)\n"
        ));
    }
    assert_eq!(
        parse(&source).unwrap_err().to_string(),
        "E_GROUP_WORK_LIMIT at 1134:7"
    );
}

#[test]
fn json_distinguishes_lexemes_from_document_errors() {
    let d = parse(&fixture("g")).unwrap();
    let data: Value = serde_json::from_str(&to_json_projection(&d).unwrap()).unwrap();
    let mutate = |field: &str, value: Value, code: &str, at: &str| {
        let mut value_tree = data.clone();
        let first_voice = value_tree["rows"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|r| r["kind"] == "voice")
            .unwrap();
        first_voice[field] = value;
        let input = serde_json::to_string(&value_tree).unwrap();
        let position = input.find(at).unwrap() + 1;
        assert_eq!(
            from_json_projection(&input).unwrap_err().0.to_string(),
            format!("{code} at 1:{position}")
        );
    };
    mutate("members", json!(["bad id"]), "E_JSON_VALUE", "\"bad id\"");
    mutate("targets", json!(["l1.1.1"]), "E_JSON_VALUE", "\"l1.1.1\"");
    mutate("name", json!(""), "E_JSON_VALUE", "\"\",\"role\"");
    mutate("role", json!("tenor"), "E_JSON_VALUE", "\"tenor\"");
    mutate(
        "members",
        json!(["missing"]),
        "E_JSON_DSL",
        "[{\"id\":\"intro\"",
    );
    mutate(
        "targets",
        json!(["l120"]),
        "E_JSON_DSL",
        "[{\"id\":\"intro\"",
    );
}

#[test]
fn nested_act_styles_partial_pins_and_empty_lines_preserve_credit() {
    let base = BASE.replace("meta words \"2\"\n", "");
    let source = format!(
        "{base}{}",
        concat!(
            "l2 001000..002000 \"\"\n",
            "l3 002000..003000 \"Nava keli\"\n",
            "expr l3 +adlib\n",
            "voice duo primary \"Duo Kelan\" voice mid ~shade(duo)\n",
            "voice mid background-vocalist \"Act Tavi\" voice ana\n",
            "voice ana feature \"Ana Vale\" l1 l2 l3 ~shade(ana) ~shade(kept)\n",
            "voice ben vocalist \"Ben Oduya\" l2 l3.2\n",
            "stage edge l1 ~shade(edge)\n",
            "group-order stage edge voice missing voice duo voice ana\n",
        )
    );
    let d = parse(&source).unwrap();
    d.check_strict().unwrap();
    let v = view(&source);
    assert_eq!(credits(&v, 0), ["ana"]);
    assert_eq!(credits(&v, 3), ["ana", "ben"]);
    assert_eq!(v["lines"][1]["roleVoice"], Value::Null);
    assert_eq!(v["lines"][2]["roleVoice"], 2);
    assert_eq!(v["styleGroups"][1]["id"], "duo");
    assert_eq!(v["styleGroups"][1]["text"], json!([[0, 4]]));
    assert_eq!(
        v["styleGroups"][2]["intents"],
        json!(["~shade(ana)", "~shade(kept)"])
    );
    assert_eq!(
        v["groupOrder"]["groups"][1],
        json!({"kind":"voice","id":"missing"})
    );
    roundtrip(&source, &canonicalize(&d));
}

#[test]
fn retime_keeps_voice_rows_and_opaque_bytes_in_place() {
    let source =
        BASE.to_owned() + "voice ana primary \"Ana Vale\" l1 # credit\ngroup-order voice ana\n";
    let (edited, _) = retime(
        source.as_bytes(),
        "l1.1",
        "000000..000500",
        Default::default(),
    )
    .unwrap();
    assert_eq!(
        edited,
        source.replacen("voice ana", "sync l1 1:000000..000500\nvoice ana", 1)
    );
}

#[test]
fn randomized_voice_files_preserve_order_coverage_and_round_trip() {
    let mut state = 0xA9E7_4B20u32;
    let mut next = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        state >> 16
    };
    for case in 0..160 {
        let mut source = BASE.replace("meta words \"2\"\n", "");
        source.push_str(
            "l3 001000..002000 \"Vefa tavi\"\nsection hook\nl7 002000..003000 \"Nava keli\"\n",
        );
        let voice_count = (next() % 9 + 1) as usize;
        let mut expected = vec![Vec::new(); 6];
        for i in 0..voice_count {
            let role = if i == 0 { "primary" } else { "feature" };
            source.push_str(&format!("voice v{i} {role} \"Vale {i}\""));
            if i + 1 < voice_count && next() % 2 == 0 {
                source.push_str(&format!(" voice v{}", i + 1));
            }
            let mut mask = 0;
            for _ in 0..(next() % 7) {
                let (target, slots) = [
                    ("verse", 0b001111),
                    ("l3", 0b001100),
                    ("l7.2", 0b100000),
                    ("l1.2..l7.1", 0b011110),
                    ("l3..l7", 0b111100),
                    ("verse..hook", 0b111111),
                ][(next() % 6) as usize];
                source.push(' ');
                source.push_str(target);
                mask |= slots;
            }
            if next() % 4 == 0 {
                source.push_str(" ~shade(cyan) ~shade(blue)");
            }
            source.push('\n');
            for (slot, ids) in expected.iter_mut().enumerate() {
                if mask & (1 << slot) != 0 {
                    ids.push(format!("v{i}"));
                }
            }
        }
        if next() % 2 == 0 {
            source.push_str("group-order voice absent");
            for i in (0..voice_count).rev() {
                source.push_str(&format!(" voice v{i}"));
            }
            source.push('\n');
        }
        source.push_str("stage edge l1\nrel call-response answer l7.2 l1.1\n");
        let d = parse(&source).unwrap();
        let canonical = canonicalize(&d);
        roundtrip(&source, &canonical);
        let v = view(&source);
        for (i, ids) in expected.iter().enumerate() {
            assert_eq!(credits(&v, i), *ids, "case {case} at slot {i}");
        }
        assert_eq!(v["callResponses"][0]["targets"], json!(["l7.2", "l1.1"]));
    }
}

#[test]
fn two_primaries_leave_no_fallback_voice() {
    let base = BASE.replace("meta words \"2\"\n", "");
    let sole =
        format!("{base}l2 001000..002000 \"Nava keli\"\nvoice ana primary \"Ana\" l1 ~glow\n");
    assert_eq!(view(&sole)["fallbackVoice"], "ana");
    let two = format!("{sole}voice ben primary \"Ben\" ~glow\n");
    parse(&two).unwrap().check_strict().unwrap();
    assert_eq!(view(&two)["fallbackVoice"], Value::Null);
}

#[test]
fn sole_primary_fallback_covers_an_empty_unassigned_line() {
    let base = BASE.replace("meta words \"2\"\n", "");
    let source = format!("{base}l2 001000..002000 \"\"\nvoice ana primary \"Ana\" l1 ~glow\n");
    parse(&source).unwrap().check_strict().unwrap();
    let v = view(&source);
    assert_eq!(v["fallbackVoice"], "ana");
    let group = v["styleGroups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["id"] == "ana")
        .unwrap();
    assert!(covers(&group["lines"], 0));
    assert!(covers(&group["lines"], 1));
}
