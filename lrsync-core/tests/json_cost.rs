use lrsync_core::{from_json_projection, to_json_projection};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
struct Counting;
fn add(n: usize) {
    let live = LIVE.fetch_add(n, SeqCst) + n;
    PEAK.fetch_max(live, SeqCst);
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = System.alloc(l);
        if !p.is_null() {
            add(l.size());
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), SeqCst);
        System.dealloc(p, l);
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        add(n);
        let q = System.realloc(p, l, n);
        if !q.is_null() {
            LIVE.fetch_sub(l.size(), SeqCst);
        } else {
            LIVE.fetch_sub(n, SeqCst);
        }
        q
    }
}
#[global_allocator]
static ALLOC: Counting = Counting;
const H: &str = r#"{"$schema":"https://lrsync.studio/spec/lrsync-v1.schema.json","version":"1","meta":[],"rows":["#;
fn measure(name: &str, input: &str) {
    let base = LIVE.load(SeqCst);
    PEAK.store(base, SeqCst);
    let start = std::time::Instant::now();
    let result = from_json_projection(input);
    let elapsed = start.elapsed();
    let peak = PEAK.load(SeqCst).saturating_sub(base);
    assert!(peak <= 4 * input.len() + 16 * 1048576, "{name}: {peak}");
    eprintln!(
        "COST {name} bytes={} time_us={} peak_heap={} result={}",
        input.len(),
        elapsed.as_micros(),
        peak,
        result.as_ref().map(|_| "OK").unwrap_or_else(|e| e.0.code)
    );
    if name.starts_with("dense_") || name == "cross_line_spans" {
        assert!(result.is_ok(), "{name}");
        assert!(
            elapsed.as_secs_f64() < if cfg!(debug_assertions) { 20.0 } else { 2.0 },
            "{name}: {elapsed:?}"
        );
    }
    if name == "million_blank" {
        let d = result.unwrap();
        let json = to_json_projection(&d).unwrap();
        let again = from_json_projection(&json).unwrap();
        assert_eq!(
            lrsync_core::canonicalize(&d),
            lrsync_core::canonicalize(&again)
        );
    }
}
#[test]
fn bounded_import_heap() {
    if let Ok(path) = std::env::var("LRSYNC_COST_INPUT") {
        let input = std::fs::read_to_string(&path).unwrap();
        if path.ends_with(".lrsync") {
            let base = LIVE.load(SeqCst);
            PEAK.store(base, SeqCst);
            lrsync_core::validate(&input).unwrap();
            let peak = PEAK.load(SeqCst).saturating_sub(base);
            eprintln!("COST DSL {} bytes={} peak_heap={peak}", path, input.len());
            assert!(peak <= 4 * input.len() + 16 * 1048576);
        } else {
            measure(
                std::path::Path::new(&path)
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap(),
                &input,
            );
        }
        return;
    }
    for (name, forward, slices) in [
        ("dense_expr", false, false),
        ("dense_forward_short", true, false),
        ("dense_slices", false, true),
    ] {
        let dsl = dense(forward, slices);
        let base = LIVE.load(SeqCst);
        PEAK.store(base, SeqCst);
        let start = std::time::Instant::now();
        let doc = lrsync_core::parse(&dsl).unwrap();
        assert!(start.elapsed().as_secs_f64() < if cfg!(debug_assertions) { 20.0 } else { 2.0 });
        let peak = PEAK.load(SeqCst).saturating_sub(base);
        eprintln!("COST DSL {name} bytes={} peak_heap={peak}", dsl.len());
        assert!(peak <= 4 * dsl.len() + 16 * 1048576, "DSL {name}: {peak}");
        let json = to_json_projection(&doc).unwrap();
        measure(name, &json);
        assert!(from_json_projection(&json).is_ok());
    }
    cross_line_spans();
    // Generated equivalents of the critic's dense arrays, long fields and opaque rows.
    for (name, prefix, unit, suffix) in [
        (
            "tokens",
            r#"{"kind":"expr","groups":[{"target":"l1","tokens":["#,
            "\"\",",
            "\"\"]}]}]}",
        ),
        (
            "targets",
            r#"{"kind":"rel","relation":"rhyme","id":"r","targets":["#,
            "\"\",",
            "\"\"]}]}",
        ),
        (
            "bindings",
            r#"{"kind":"sync","target":"l1","bindings":["#,
            "{},",
            "{}]}]}",
        ),
        ("rows", "", "{},", "{}]}"),
        (
            "meta",
            "",
            "{\"key\":\"a\",\"value\":\"\"},",
            "{\"key\":\"a\",\"value\":\"\"}],\"rows\":[]}",
        ),
        ("xbare", "{\"kind\":\"x\",\"row\":\"x-a", " b", "\"}]}"),
        (
            "xquoted",
            "{\"kind\":\"x\",\"row\":\"x-a ",
            "\\\"b\\\" ",
            "\\\"p\\\"\"}]}",
        ),
        (
            "xspaces",
            "{\"kind\":\"x\",\"row\":\"x-a ",
            " ",
            "\\\"p\\\"\"}]}",
        ),
        (
            "text",
            "{\"kind\":\"line\",\"label\":\"l1\",\"start\":0,\"end\":1,\"text\":\"",
            "\\u0041",
            "\"}]}",
        ),
        (
            "exprlong",
            "{\"kind\":\"expr\",\"groups\":[{\"target\":\"l1\",\"tokens\":[\"@x-a:",
            "a",
            "\"]}]}]}",
        ),
        (
            "validtokens",
            "{\"kind\":\"expr\",\"groups\":[{\"target\":\"l1\",\"tokens\":[",
            "\"@soft\",",
            "\"@soft\"]}]}]}",
        ),
        (
            "xrows",
            "",
            "{\"kind\":\"x\",\"row\":\"x-a \\\"p\\\"\"},",
            "{\"kind\":\"x\",\"row\":\"x-a \\\"p\\\"\"}]}",
        ),
        ("metalong", "", "a", "\"}],\"rows\":[]}"),
    ] {
        let head = if name == "meta" {
            H.replace("[],\"rows\":[", "[")
        } else if name == "metalong" {
            H.replace("[],\"rows\":[", "[{\"key\":\"title\",\"value\":\"")
        } else {
            H.into()
        };
        let n = (67_108_864 - head.len() - prefix.len() - suffix.len()) / unit.len();
        let input = format!("{head}{prefix}{}{suffix}", unit.repeat(n));
        measure(name, &input);
    }
    let input = format!("{{{}", " ".repeat(67_108_864));
    measure("overcap", &input);
    let input = format!("{{{}{}", " ".repeat(67_108_000), H[1..].to_owned() + "]}");
    measure("padding", &input);
    let opaque_prefix = H.replace("\"1\"", "\"2\"")
        + r#"{"kind":"opaque","row":"section verse"},{"kind":"opaque","row":"l1 000000..000001 \"a\""},"#;
    for n in [1_000_000, 1_048_546, 1_048_547, 2_000_000] {
        let blank_rows = r#"{"kind":"opaque","row":""},"#.repeat(n);
        let input = format!(
            "{opaque_prefix}{blank_rows}{}",
            r#"{"kind":"opaque","row":"newthing"}]}"#
        );
        measure(
            if n == 1_000_000 {
                "million_blank"
            } else {
                "opaque_boundary"
            },
            &input,
        );
    }
    critic_big_shapes();
    critic_combined_shapes();
    schema_x_bidi_regression();
    let forward = format!(
        "{}/fixtures/forward/v9_unknown_statement.lrsync",
        env!("CARGO_MANIFEST_DIR")
    );
    for strict in [false, true] {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_lrsync"));
        command.arg("to-json").arg(&forward);
        if strict {
            command.arg("--strict");
        }
        let output = command.output().unwrap();
        assert_eq!(output.status.success(), !strict);
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("warning: W_FORWARD_CONTENT at 1:1")
        );
        assert_eq!(output.stdout.is_empty(), strict);
    }
    for input in [
        "",
        "\u{feff}{}",
        "{\"rows\":[{\"kind\":\"section\",\"id\":\"verse\"},]}",
    ] {
        assert_eq!(
            from_json_projection(input).unwrap_err().0.code,
            "E_JSON_SYNTAX"
        );
    }
}

fn schema_x_bidi_regression() {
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
    for row in ["x-acme \u{202e} \"p\"", "x-acme l1 \"p\"", "x-acme \"p\""] {
        let input = serde_json::json!({"$schema":"https://lrsync.studio/spec/lrsync-v1.schema.json","version":"1","meta":[],"rows":[{"kind":"section","id":"verse"},{"kind":"line","label":"l1","start":0,"end":1,"text":"a"},{"kind":"x","row":row}]});
        let valid = !row.contains('\u{202e}');
        assert_eq!(schemas.validate(&input, index).is_ok(), valid, "{row}");
        assert_eq!(
            from_json_projection(&input.to_string()).is_ok(),
            valid,
            "{row}"
        );
    }
}

fn dense(forward: bool, slices: bool) -> String {
    let mut body = String::new();
    let mut declarations = String::new();
    let mut expressions = String::new();
    for n in 1..1000 {
        let text = if slices {
            "a".repeat(512)
        } else {
            vec!["aa"; 512].join(" ")
        };
        let line = format!("l{n} 000000..000001 \"{text}\"\n");
        let decl = if slices {
            format!("slices l{n}.1 {}\n", vec!["\"a\""; 512].join(" "))
        } else {
            String::new()
        };
        let ptr = |i| {
            if slices {
                format!("l{n}.1.{i}")
            } else {
                format!("l{n}.{i}")
            }
        };
        let token = if forward { "+a" } else { "+soft" };
        let mut row = String::from("expr");
        for i in 1..=512 {
            row.push_str(&format!(" {} {token}", ptr(i)));
        }
        'outer: for i in 1..512 {
            for j in i + 1..=512 {
                let group = format!(" {}..{} {token}", ptr(i), ptr(j));
                if row.len() + group.len() > 16300 {
                    break 'outer;
                }
                row.push_str(&group);
            }
        }
        row.push('\n');
        if body.len() + declarations.len() + expressions.len() + line.len() + decl.len() + row.len()
            > 1_048_400
        {
            break;
        }
        body.push_str(&line);
        declarations.push_str(&decl);
        expressions.push_str(&row);
    }
    format!(
        "lrsync v{}\nsection verse\n{body}{declarations}{expressions}",
        if forward { "2" } else { "1" }
    )
}

// Critic P4 big/: near-cap extension, relation, declaration and slice-expression shapes.
fn critic_big_shapes() {
    for shape in [
        "xrows",
        "xrows_fwd",
        "xscoped",
        "rels",
        "decl_only",
        "slices_many",
        "slices_many_fwd",
        "long_words",
        "long_words_fwd",
    ] {
        let forward = shape.ends_with("_fwd");
        let mut dsl = format!("lrsync v{}\n", if forward { "2" } else { "1" });
        if shape.starts_with('x') || shape == "rels" {
            if forward {
                dsl.push_str("zap\n");
            }
            dsl.push_str("section v\nl1 000000..000001 \"a b\"\n");
            let mut n = 0;
            loop {
                let row = if shape.starts_with("xrows") {
                    "x-a \"\"\n".into()
                } else if shape == "xscoped" {
                    "x-a l1 \"\"\n".into()
                } else {
                    format!("rel rhyme q{n} l1 l1.1\n")
                };
                if dsl.len() + row.len() > 1_048_500 {
                    break;
                }
                dsl.push_str(&row);
                n += 1;
            }
        } else {
            dsl.push_str("section v\n");
            let mut decl = String::new();
            let mut expr = String::new();
            for n in 1..10000 {
                let long = shape.starts_with("long_words");
                let words = if long { 1 } else { 512 };
                let text = if long {
                    "a".repeat(2000)
                } else {
                    vec!["aa"; 512].join(" ")
                };
                let line = format!("l{n} 000000..000001 \"{text}\"\n");
                let mut dl = String::new();
                let mut er = String::from("expr");
                for w in 1..=words {
                    dl.push_str(&format!(
                        "slices l{n}.{w} {}\n",
                        vec!["\"a\""; if long { 2000 } else { 2 }].join(" ")
                    ));
                    if long {
                        for i in 1..=700 {
                            er.push_str(&format!(
                                " l{n}.{w}.{i} {}",
                                if forward { "+a" } else { "+soft" }
                            ));
                        }
                    } else {
                        er.push_str(&format!(
                            " l{n}.{w}.1 {}",
                            if forward { "+a" } else { "+soft" }
                        ));
                    }
                }
                er.push('\n');
                if shape == "decl_only" {
                    er.clear();
                }
                if dsl.len() + decl.len() + expr.len() + line.len() + dl.len() + er.len()
                    > 1_048_500
                {
                    break;
                }
                dsl.push_str(&line);
                decl.push_str(&dl);
                expr.push_str(&er);
            }
            dsl.push_str(&decl);
            dsl.push_str(&expr);
        }
        let base = LIVE.load(SeqCst);
        PEAK.store(base, SeqCst);
        let doc = lrsync_core::parse(&dsl).unwrap();
        let peak = PEAK.load(SeqCst) - base;
        eprintln!(
            "COST DSL critic_{shape} bytes={} peak_heap={peak}",
            dsl.len()
        );
        assert!(peak <= 4 * dsl.len() + 16 * 1048576, "{shape}: {peak}");
        let json = to_json_projection(&doc).unwrap();
        drop(doc);
        measure(&format!("critic_{shape}"), &json);
    }
}

// Catch segment-vector growth cliffs when dense authoring and tiny extensions coexist.
fn critic_combined_shapes() {
    for (name, lines, slices) in [
        ("expr_x_40", 40, false),
        ("expr_x_45", 45, false),
        ("expr_x_50", 50, false),
        ("slices_sync_x", 16, true),
    ] {
        let mut dsl = String::from("lrsync v1\nsection v\n");
        let mut declarations = String::new();
        let mut segments = String::new();
        let mut segment_count = 0;
        for n in 1..=lines {
            let words = if slices { 256 } else { 512 };
            dsl.push_str(&format!(
                "l{n} 000000..000000 \"{}\"\n",
                vec![if slices { "aa" } else { "a" }; words].join(" ")
            ));
            if slices {
                segments.push_str(&format!("sync l{n}"));
                for w in 1..=words {
                    declarations.push_str(&format!("slices l{n}.{w} \"a\" \"a\"\n"));
                    for s in 1..=2 {
                        segments.push_str(&format!(" {w}.{s}:000000..000000"));
                    }
                }
                segments.push('\n');
                segment_count += 1;
            }
            segments.push_str(&format!("expr l{n} ~a"));
            segment_count += 1;
            for w in 1..=words {
                if slices {
                    for s in 1..=2 {
                        segments.push_str(&format!(" l{n}.{w}.{s} +soft"));
                        segment_count += 1;
                    }
                } else {
                    segments.push_str(&format!(" l{n}.{w} ~a"));
                    segment_count += 1;
                }
            }
            segments.push('\n');
        }
        dsl.push_str(&declarations);
        dsl.push_str(&segments);
        while dsl.len() + 7 <= 1_048_500 {
            dsl.push_str("x-a \"\"\n");
            segment_count += 1;
        }
        assert!((1_048_490..=1_048_576).contains(&dsl.len()));
        if name == "expr_x_45" {
            assert!(segment_count > 1 << 17);
        }
        let base = LIVE.load(SeqCst);
        PEAK.store(base, SeqCst);
        let start = std::time::Instant::now();
        let doc = lrsync_core::parse(&dsl).unwrap();
        let elapsed = start.elapsed();
        let peak = PEAK.load(SeqCst) - base;
        let budget = 4 * dsl.len() + 16 * 1048576;
        eprintln!("COST DSL combined_{name} bytes={} segments={segment_count} time_us={} peak_heap={peak} budget={budget}", dsl.len(), elapsed.as_micros());
        assert!(peak <= budget, "{name}: {peak} > {budget}");
        assert!(
            elapsed.as_secs_f64() < if cfg!(debug_assertions) { 20.0 } else { 2.0 },
            "{name}: {elapsed:?}"
        );
        let json = to_json_projection(&doc).unwrap();
        drop(doc);
        measure(&format!("dense_combined_{name}"), &json);
    }
}

fn cross_line_spans() {
    let mut dsl = String::from("lrsync v1\nsection v\n");
    for n in 1..=400 {
        // Preserve the near-MiB critic shape while declaring only endpoint words.
        let mut words = vec!["a"; 512];
        if n == 1 || n == 400 {
            for w in words.iter_mut().take(if n == 1 { 512 } else { 61 }) {
                *w = "aa";
            }
        }
        dsl.push_str(&format!("l{n} 000000..000000 \"{}\"\n", words.join(" ")));
    }
    for n in [1, 400] {
        for w in 1..=if n == 1 { 512 } else { 61 } {
            dsl.push_str(&format!("slices l{n}.{w} \"a\" \"a\"\n"));
        }
    }
    for r in 0..121 {
        dsl.push_str(&format!("rel rhyme r{r}"));
        for w in 1..=256 {
            dsl.push_str(&format!(
                " l1.{}.1..l400.{}.1",
                w + (r % 2) * 256,
                r / 2 + 1
            ));
        }
        dsl.push('\n');
    }
    assert!((1_000_000..=1_048_576).contains(&dsl.len()));
    let base = LIVE.load(SeqCst);
    PEAK.store(base, SeqCst);
    let start = std::time::Instant::now();
    let doc = lrsync_core::parse(&dsl).unwrap();
    let elapsed = start.elapsed();
    let peak = PEAK.load(SeqCst) - base;
    assert!(peak <= 4 * dsl.len() + 16 * 1048576);
    eprintln!(
        "COST DSL cross_line_spans bytes={} time_us={} peak_heap={peak}",
        dsl.len(),
        elapsed.as_micros()
    );
    assert!(elapsed.as_secs_f64() < if cfg!(debug_assertions) { 20.0 } else { 2.0 });
    let json = to_json_projection(&doc).unwrap();
    drop(doc);
    measure("cross_line_spans", &json);
}
