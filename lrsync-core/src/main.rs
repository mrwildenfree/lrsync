use std::env;
use std::fs;
use std::io::{self, Read};
use std::process::ExitCode;

use lrsync_core::{
    cadence, cadence_json, canonicalize, edit, fixture_corpus_report, from_json_projection,
    from_lyrics_bytes, parse, retime, to_json_projection, validate_tier, words, RetimeOptions,
    Tier, DEFAULT_DIVISION,
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1).peekable();
    let mut leading_strict = false;
    while args.next_if(|arg| arg == "--strict").is_some() {
        leading_strict = true;
    }
    let Some(command) = args.next() else {
        return Err(usage());
    };
    if command == "edit" {
        return edit_command(args, leading_strict);
    }
    if command == "from-lyrics" {
        return run_from_lyrics(args);
    }
    let strict = env::args().any(|a| a == "--strict");
    let mut args = args.filter(|a| a != "--strict");

    match command.as_str() {
        "validate" => {
            let (tier, path) = parse_validate_args(args)?;
            let input = read_source(&path)?;
            let doc = parse(&input).map_err(|e| e.to_string())?;
            report_warnings(&doc, strict)?;
            drop(doc);
            match tier {
                Some(tier) => {
                    validate_tier(&input, tier).map_err(|error| error.to_string())?;
                    eprintln!(
                        "valid; uninterpreted families: ~ intents, x- extensions, stage groups{}",
                        match tier {
                            Tier::Core => ", expr profiles/modes, rel relations",
                            Tier::Expression => ", rel relations",
                            Tier::Relation => "",
                        }
                    );
                    Ok(())
                }
                None => Ok(()),
            }
        }
        "canonicalize" => {
            let path = parse_single_path(args)?;
            let input = read_source(&path)?;
            let document = parse(&input).map_err(|error| error.to_string())?;
            report_warnings(&document, strict)?;
            print!("{}", canonicalize(&document));
            Ok(())
        }
        "to-json" => {
            let path = parse_single_path(args)?;
            let input = read_source(&path)?;
            let document = parse(&input).map_err(|error| error.to_string())?;
            report_warnings(&document, strict)?;
            let projection = to_json_projection(&document).map_err(|error| error.to_string())?;
            print!("{projection}");
            Ok(())
        }
        "from-json" => {
            let path = parse_single_path(args)?;
            let input = read_source_limit(&path, 67_108_864)?;
            let document = from_json_projection(&input).map_err(|error| error.to_string())?;
            report_warnings(&document, strict)?;
            print!("{}", canonicalize(&document));
            Ok(())
        }
        "cadence" => {
            let (division, json, path) = parse_cadence_args(args)?;
            let input = read_source(&path)?;
            let document = parse(&input).map_err(|error| error.to_string())?;
            report_warnings(&document, strict)?;
            let rows = cadence(&document, division).map_err(|e| match e.code {
                "E_CADENCE_METER" => {
                    format!("{e}: division {division} produces fractional steps per bar")
                }
                "E_CADENCE_DIVISION" => format!("{e}: division must be 1, 2, 3, 4, 6, 8 or 12"),
                _ => e.to_string(),
            })?;
            if json {
                println!("{}", cadence_json(rows.as_deref()));
            } else if let Some(rows) = rows {
                for row in rows {
                    println!("{row}");
                }
            } else {
                println!("No tempo map.");
            }
            Ok(())
        }
        "words" => {
            let path = parse_words_args(args)?;
            let input = read_source(&path)?;
            let document = parse(&input).map_err(|error| error.to_string())?;
            report_warnings(&document, strict)?;
            print!("{}", words(&document));
            Ok(())
        }
        "retime" => {
            let path = args.next().ok_or_else(usage)?;
            let pointer = args.next().ok_or_else(|| "E_POINTER at 1:1".to_owned())?;
            let timing = args.next().ok_or_else(|| "E_TIME at 1:1".to_owned())?;
            let mut options = RetimeOptions::default();
            let mut confidence = None;
            while let Some(flag) = args.next() {
                match flag.as_str() {
                    "--kept" | "--proposal" if options.kept.is_none() => {
                        options.kept = Some(flag == "--kept");
                    }
                    "--confidence" if confidence.is_none() => {
                        confidence = Some(args.next().ok_or_else(|| "E_NUMBER at 1:1".to_owned())?);
                    }
                    "--grow-line" if !options.grow_line => options.grow_line = true,
                    _ => return Err("E_RETIME_OPTIONS at 1:1".into()),
                }
            }
            options.confidence = confidence.as_deref();
            let input = read_source(&path)?;
            let (text, edited) =
                retime(input.as_bytes(), &pointer, &timing, options).map_err(|e| e.to_string())?;
            report_warnings(&edited, strict)?;
            print!("{text}");
            Ok(())
        }
        "corpus-report" => {
            reject_extra_args(args)?;
            print!("{}", fixture_corpus_report()?);
            Ok(())
        }
        _ => Err(usage()),
    }
}

fn edit_command(mut args: impl Iterator<Item = String>, mut strict: bool) -> Result<(), String> {
    let path = args.next().ok_or_else(usage)?;
    let line = args.next().ok_or_else(|| "E_POINTER at 1:1".to_owned())?;
    let lyric = args.next().ok_or_else(|| "E_EDIT_TEXT at 1:1".to_owned())?;
    if let Some(flag) = args.next() {
        if flag != "--strict" {
            return Err(usage());
        }
        strict = true;
    }
    reject_extra_args(args)?;
    let input = read_source(&path)?;
    let (text, document) = edit(input.as_bytes(), &line, &lyric).map_err(|e| e.to_string())?;
    report_warnings(&document, strict)?;
    print!("{text}");
    Ok(())
}

fn run_from_lyrics(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let title = match args.next().as_deref() {
        None => None,
        Some("--title") => Some(args.next().ok_or_else(usage)?),
        _ => return Err(usage()),
    };
    reject_extra_args(args)?;

    const LIMIT: u64 = 1_048_576;
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("stdin: {e}"))?;
    if bytes.len() as u64 > LIMIT {
        return Err("E_PAYLOAD_LIMIT at 1:1".into());
    }
    print!(
        "{}",
        from_lyrics_bytes(&bytes, title.as_deref()).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn report_warnings(document: &lrsync_core::Document, strict: bool) -> Result<(), String> {
    for warning in document.warnings() {
        eprintln!("warning: {warning}");
    }
    if strict {
        document.check_strict().map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn read_source(path: &str) -> Result<String, String> {
    read_source_limit(path, 1_048_576)
}

fn read_source_limit(path: &str, limit: u64) -> Result<String, String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|e| format!("{path}: {e}"))?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{path}: {e}"))?;
    if bytes.len() as u64 > limit {
        return Err("E_PAYLOAD_LIMIT at 1:1".into());
    }
    String::from_utf8(bytes).map_err(|e| {
        if limit == 67_108_864 {
            let prefix = &e.as_bytes()[..e.utf8_error().valid_up_to()];
            let line = prefix.iter().filter(|&&b| b == b'\n').count() + 1;
            let column = prefix
                .iter()
                .rposition(|&b| b == b'\n')
                .map_or(prefix.len() + 1, |last| prefix.len() - last);
            return format!("E_UTF8 at {line}:{column}");
        }
        // Preserve DSL byte-entry diagnostic precedence.
        lrsync_core::parse_bytes(e.as_bytes())
            .unwrap_err()
            .to_string()
    })
}

fn parse_validate_args(
    mut args: impl Iterator<Item = String>,
) -> Result<(Option<Tier>, String), String> {
    let Some(first) = args.next() else {
        return Err(usage());
    };

    if first == "--tier" {
        let Some(tier) = args.next() else {
            return Err(usage());
        };
        let Some(path) = args.next() else {
            return Err(usage());
        };
        if args.next().is_some() {
            return Err(usage());
        }

        return Ok((Some(parse_tier(&tier)?), path));
    }

    if args.next().is_some() {
        return Err(usage());
    }

    Ok((None, first))
}

fn parse_cadence_args(
    mut args: impl Iterator<Item = String>,
) -> Result<(u8, bool, String), String> {
    let mut division = None;
    let mut json = false;
    let mut path = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--division" if division.is_none() => {
                let value = args.next().ok_or_else(usage)?;
                let value = value
                    .parse::<u8>()
                    .ok()
                    .filter(|n| n.to_string() == value)
                    .ok_or_else(|| {
                        "E_CADENCE_DIVISION: division must be 1, 2, 3, 4, 6, 8 or 12".to_owned()
                    })?;
                division = Some(value);
            }
            "--json" if !json => json = true,
            value if !value.starts_with("--") && path.is_none() => path = Some(arg),
            _ => return Err(usage()),
        }
    }
    Ok((
        division.unwrap_or(DEFAULT_DIVISION),
        json,
        path.ok_or_else(usage)?,
    ))
}

fn parse_single_path(mut args: impl Iterator<Item = String>) -> Result<String, String> {
    let Some(path) = args.next() else {
        return Err(usage());
    };

    if args.next().is_some() {
        return Err(usage());
    }

    Ok(path)
}

fn parse_words_args(args: impl Iterator<Item = String>) -> Result<String, String> {
    let mut json = false;
    let mut path = None;
    for arg in args {
        match arg.as_str() {
            "--json" if !json => json = true,
            value if !value.starts_with("--") && path.is_none() => path = Some(arg),
            _ => return Err(usage()),
        }
    }
    path.ok_or_else(usage)
}

fn reject_extra_args(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    if args.next().is_some() {
        return Err(usage());
    }

    Ok(())
}

fn parse_tier(input: &str) -> Result<Tier, String> {
    match input {
        "core" => Ok(Tier::Core),
        "expression" => Ok(Tier::Expression),
        "relation" => Ok(Tier::Relation),
        _ => Err(format!("unknown tier `{input}`")),
    }
}

fn usage() -> String {
    "usage: lrsync validate [--strict] [--tier <core|expression|relation>] <path>\n       lrsync <canonicalize|to-json|from-json> <path>\n       lrsync cadence [--division <N>] [--json] <path>\n       lrsync words [--json] <path>\n       lrsync retime <path> <pointer> <start>..<end> [--kept | --proposal [--confidence <c>]] [--grow-line] [--strict]\n       lrsync edit <path> l<N> <text> [--strict]\n       lrsync from-lyrics [--title <title>] < lyric.txt\n       lrsync corpus-report".to_owned()
}
