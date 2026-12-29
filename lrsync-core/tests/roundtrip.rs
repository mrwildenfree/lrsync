use lrsync_core::{canonicalize, from_json_projection, parse, parse_bytes, to_json_projection};
use std::{fs, path::PathBuf};
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}
#[test]
fn fixture_roundtrips_and_malformed_codes() {
    for class in [
        "canonical",
        "normalization",
        "preservation",
        "forward",
        "malformed",
    ] {
        for entry in fs::read_dir(root().join(class)).unwrap() {
            let p = entry.unwrap().path();
            if p.extension().is_none_or(|e| e != "lrsync") {
                continue;
            }
            let bytes = fs::read(&p).unwrap();
            if class == "malformed" {
                let e = parse_bytes(&bytes)
                    .and_then(|d| d.check_strict())
                    .expect_err(&p.display().to_string());
                assert_eq!(
                    e.to_string(),
                    fs::read_to_string(p.with_extension("code")).unwrap().trim(),
                    "{}: {e}",
                    p.display()
                );
                assert!(e.line > 0 && e.column > 0);
                continue;
            }
            let s = std::str::from_utf8(&bytes).unwrap();
            let d = parse(s).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            let c = canonicalize(&d);
            assert_eq!(canonicalize(&parse(&c).unwrap()), c, "{}", p.display());
            if class != "normalization" {
                assert_eq!(c, s, "{}", p.display())
            } else if p.to_string_lossy().contains(".input.") {
                assert_eq!(
                    c,
                    fs::read_to_string(p.to_string_lossy().replace(".input.", ".expected."))
                        .unwrap(),
                    "{}",
                    p.display()
                )
            }
            assert_eq!(
                canonicalize(&from_json_projection(&to_json_projection(&d).unwrap()).unwrap()),
                c
            );
        }
    }
}
