use lrsync_core::fixture_corpus_report;
use std::{fs, path::PathBuf};
#[test]
fn fixture_inventory_matches_corpus_report_inventory() {
    let report = fixture_corpus_report().unwrap();
    assert_eq!(report, fixture_corpus_report().unwrap());
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let mut inventory = vec![];
    for folder in fs::read_dir(root).unwrap() {
        for p in fs::read_dir(folder.unwrap().path()).unwrap() {
            let p = p.unwrap().path();
            if p.extension().is_some_and(|e| e == "lrsync" || e == "json") {
                inventory.push(format!(
                    "{}/{}",
                    p.parent().unwrap().file_name().unwrap().to_str().unwrap(),
                    p.file_name().unwrap().to_str().unwrap()
                ));
            } else {
                assert_eq!(p.extension().unwrap(), "code");
                assert!(p.with_extension("lrsync").exists() || p.with_extension("json").exists());
            }
        }
    }
    let mut reported: Vec<_> = report
        .lines()
        .skip(1)
        .map(|r| r.split('\t').nth(1).unwrap().to_owned())
        .collect();
    inventory.sort();
    reported.sort();
    assert_eq!(inventory, reported);
}

#[test]
fn rejection_catalog_and_minimum_corpus_are_covered() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let mut covered = std::collections::BTreeSet::new();
    let mut count = 0;
    for dir in fs::read_dir(root).unwrap() {
        for p in fs::read_dir(dir.unwrap().path()).unwrap() {
            let p = p.unwrap().path();
            if p.extension().is_some_and(|x| x == "lrsync") {
                count += 1;
            }
            if p.extension().is_some_and(|x| x == "code") {
                covered.insert(
                    fs::read_to_string(p)
                        .unwrap()
                        .split_whitespace()
                        .next()
                        .unwrap()
                        .to_owned(),
                );
            }
        }
    }
    assert!(count >= 60, "{count} fixtures");
    // Generated tests cover byte-invalid UTF-8 and counts too large for disk fixtures.
    for code in [
        "E_UTF8",
        "E_JSON_DEPTH", // Defensive bound, exercised directly in json reader unit test.
        "E_PAYLOAD_LIMIT",
        "E_PHYSICAL_LINE_LIMIT",
        "E_LINE_LIMIT",
        "E_WORD_LIMIT",
        "E_REL_LIMIT",
        "E_GROUP_WORK_LIMIT",
    ] {
        covered.insert(code.into());
    }
    let spec = include_str!("../../spec/v1.md");
    for line in spec.lines().filter(|s| s.starts_with("| E_")) {
        let code = line.split('|').nth(1).unwrap().trim();
        assert!(
            covered.contains(code),
            "missing rejection-catalog fixture: {code}"
        );
    }
}
