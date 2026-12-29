use lrsync_core::{cadence, canonicalize, parse};
use std::fmt::Write;

const BODY: &str = "lrsync v1\nsection grid\nl1 000000..000001 \"A\"\n";

#[test]
fn tempo_bpm_and_meter_reject_noncanonical_spellings() {
    for bpm in [
        "0", "19", "19.999", "400.001", "401", "74.", "74.0", "74.010", "74.0123", "074", ".5",
        "1e2", "+74", "７４",
    ] {
        let error = parse(&format!("{BODY}tempo 000000 {bpm} 4/4\n")).unwrap_err();
        assert_eq!(error.to_string(), "E_TEMPO_BPM at 4:14", "{bpm}");
    }
    for meter in [
        "0/4", "33/4", "04/4", "4/04", "4/1", "4/3", "4/32", "4", "4/4/4",
    ] {
        let error = parse(&format!("{BODY}tempo 000000 74 {meter}\n")).unwrap_err();
        assert_eq!(error.to_string(), "E_TEMPO_METER at 4:17", "{meter}");
    }
}

#[test]
fn missing_tempo_field_position_includes_trailing_comment() {
    let error = parse(&format!("{BODY}tempo 000000 74 # café\n")).unwrap_err();
    assert_eq!(error.to_string(), "E_TEMPO at 4:23");
}

#[test]
fn only_namespaced_deferred_modes_are_valid_in_baseline() {
    for name in ["ahead", "behind", "early", "late"] {
        let source = format!("{BODY}expr l1 +{name}\n");
        assert_eq!(parse(&source).unwrap_err().code, "E_UNKNOWN_TOKEN");
        let namespaced = format!("{BODY}expr l1 +x-test:{name}\n");
        assert!(canonicalize(&parse(&namespaced).unwrap()).ends_with(&format!("+x-test:{name}\n")));
    }
}

#[test]
fn supported_divisions_use_query_only_meter_checks_in_anchor_order() {
    let source = format!("{BODY}tempo 000000 74 4/4\nsync l1 1:000000..000001\n");
    let doc = parse(&source).unwrap();
    for division in [1, 2, 3, 4, 6, 8, 12] {
        let rows = cadence(&doc, division).unwrap().unwrap();
        assert_eq!((rows[0].bar, rows[0].step, rows[0].offset), (1, 1, 0));
    }
    let source = format!("{BODY}tempo 000050 74 1/16\ntempo 000000 74 1/16\n");
    let doc = parse(&source).unwrap();
    assert_eq!(
        cadence(&doc, 1).unwrap_err().to_string(),
        "E_CADENCE_METER at 5:17"
    );
    assert!(cadence(&doc, 4).unwrap().unwrap().is_empty());
}

#[test]
fn spec_embeds_the_exact_worked_example_and_query_output() {
    let source = include_str!("../../spec/examples/seams-of-dreams.lrsync");
    let spec = include_str!("../../spec/v1.md");
    let example = spec
        .split_once("## 21. Canonical worked example")
        .unwrap()
        .1;
    let dsl = example.split_once("```lrsync\n").unwrap().1;
    assert_eq!(dsl.split_once("```").unwrap().0, source);
    let expected = example
        .split_once("```text\n")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let actual = cadence(&parse(source).unwrap(), 4)
        .unwrap()
        .unwrap()
        .into_iter()
        .map(|row| format!("{row}\n"))
        .collect::<String>();
    assert_eq!(actual, expected);
}

#[test]
fn cadence_excludes_spill_from_two_segments_back() {
    let source = "lrsync v1\nsection grid\nl1 000000..001000 \"A\"\n\
                  tempo 000000 20 4/4\ntempo 000100 400 1/16\ntempo 000200 40 4/4\n\
                  sync l1 1:000750..000800\n";
    let rows = cadence(&parse(source).unwrap(), 4).unwrap().unwrap();
    assert_eq!(rows[0].to_string(), "l1.1\tlead\t5\t2\t175");
}

#[test]
fn cadence_assignments_never_decrease_in_binding_start_order() {
    let words = vec!["A"; 512].join(" ");
    let mut source = format!(
        "lrsync v1\nsection grid\nl1 000000..000511 \"{words}\"\n\
         tempo 000100 400 4/4\ntempo 000185 74 6/8\ntempo 000223 120 3/4\n\
         tempo 000224 78.5 4/4\ntempo 000390 40 4/4\nsync l1"
    );
    for start in 0..512 {
        write!(source, " {}:{start:06}..{start:06}", start + 1).unwrap();
    }
    source.push('\n');
    let document = parse(&source).unwrap();
    for division in [1, 2, 3, 4, 6, 8, 12] {
        let rows = cadence(&document, division).unwrap().unwrap();
        assert_eq!(rows.len(), 512);
        for (start, pair) in rows.windows(2).enumerate() {
            assert!(
                (pair[0].bar, pair[0].step) <= (pair[1].bar, pair[1].step),
                "division {division}, {start} ms: {} then {}",
                pair[0],
                pair[1]
            );
        }
        if division == 4 {
            assert_eq!(rows[179].to_string(), "l1.180\tlead\t1\t3\t4");
            assert_eq!(rows[180].to_string(), "l1.181\tlead\t2\t1\t-5");
        }
    }
}

#[test]
fn kept_ranges_still_participate_in_strict_same_layer_checks() {
    let source = "lrsync v1\nsection grid\nl1 =000000..000400 \"A B\"\n\
                  sync l1 1=000000..000200 2:000100..000300\n";
    let document = parse(source).unwrap();
    assert_eq!(
        document.check_strict().unwrap_err().to_string(),
        "E_SYNC_OVERLAP at 4:26"
    );
    assert!(canonicalize(&document).ends_with("sync l1 1=000000..000200 2:000100..000300\n"));
}
