import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { LrsyncError, loadLrsync } from "./lrsync.mjs";

const wasm = new URL("../target/wasm32-unknown-unknown/release/lrsync_core.wasm", import.meta.url);
const lrsync = await loadLrsync(fileURLToPath(wasm));
const native = fileURLToPath(new URL("../target/debug/lrsync", import.meta.url));
const fixtures = new URL("../fixtures/", import.meta.url);
const fixture = (name) => readFileSync(new URL(`${name}.lrsync`, fixtures), "utf8");
const example = readFileSync(new URL("../../spec/examples/seams-of-dreams.lrsync", import.meta.url), "utf8");

function errorAt(code, line, column, warnings = []) {
  return (error) => {
    assert.ok(error instanceof LrsyncError);
    assert.deepEqual({ code: error.code, line: error.line, column: error.column }, { code, line, column });
    assert.deepEqual(error.warnings, warnings);
    return true;
  };
}

test("all operations on Seams of Dreams", () => {
  assert.deepEqual(lrsync.validate(example), { ok: true, warnings: [] });
  assert.deepEqual(lrsync.validate(example, { strict: true }), { ok: true, warnings: [] });
  const canonical = fixture("canonical/seams-of-dreams");
  assert.deepEqual(lrsync.canonicalize(example), { value: canonical, warnings: [] });
  const { value: json, warnings } = lrsync.toJson(example);
  assert.deepEqual(warnings, []);
  assert.deepEqual(lrsync.fromJson(json), { value: canonical, warnings: [] });
  assert.deepEqual(lrsync.toJson(lrsync.fromJson(json).value), { value: json, warnings: [] });

  const projection = JSON.parse(json);
  const { value: words } = lrsync.words(example);
  assert.deepEqual(words.meta, projection.meta);
  assert.deepEqual(words.tempo, projection.rows.filter((r) => r.kind === "tempo"));
  assert.deepEqual(words.sections, ["verse_1"]);
  assert.deepEqual(words.lines.map((line) => line.words.length), [11, 8, 8, 5]);
  assert.deepEqual(words.lines[0].words[0], {
    index: 1, text: "It", charStart: 0, charEnd: 2, utf16Start: 0, utf16End: 2,
    start: 12400, end: 12600, kept: true, layer: "lead",
  });
  assert.equal(words.lines[0].words[5].confidence, ".91");
  assert.deepEqual(words.lines[1].words[7], {
    index: 8, text: "completion", charStart: 32, charEnd: 42, utf16Start: 32, utf16End: 42,
    slices: [
      { index: 1, text: "com", utf16Start: 32, utf16End: 35, start: 17700, end: 18000, layer: "lead" },
      { index: 2, text: "ple", utf16Start: 35, utf16End: 38, start: 18000, end: 18300, kept: true, layer: "lead" },
      { index: 3, text: "tion", utf16Start: 38, utf16End: 42, start: 18300, end: 18740, layer: "lead" },
    ],
    sliceEnvelopes: [{ layer: "lead", start: 17700, end: 18740 }],
  });
  const { value: cadence } = lrsync.cadence(example);
  assert.deepEqual(cadence, lrsync.cadence(example, { division: 4 }).value);
  assert.equal(cadence.hasTempoMap, true);
  assert.equal(cadence.rows.length, 34);
  assert.deepEqual(cadence.rows[0], { pointer: "l1.1", layer: "lead", bar: 4, step: 14, offset: 35 });
  assert.notDeepEqual(lrsync.cadence(example, { division: 8 }).value, cadence);
  assert.deepEqual(lrsync.cadence(fixture("canonical/minimal")).value, { hasTempoMap: false, rows: [] });
});

test("every operation reports positioned errors through LrsyncError", () => {
  const invalid = fixture("malformed/end_before_start");
  for (const method of ["validate", "canonicalize", "toJson", "words", "cadence"]) {
    assert.throws(() => lrsync[method](invalid), errorAt("E_RANGE", 4, 4));
  }
  assert.throws(() => lrsync.fromJson("{\n?}"), errorAt("E_JSON_SYNTAX", 2, 1));
  assert.throws(() => lrsync.retime(invalid, { pointer: "l1", start: 0, end: 1 }), errorAt("E_RANGE", 4, 4));
  assert.throws(() => lrsync.edit(invalid, { line: "l1", text: "varu" }), errorAt("E_RANGE", 4, 4));
  assert.throws(() => lrsync.cadence(example, { division: 4.5 }), errorAt("E_CADENCE_DIVISION", 1, 1));
  assert.throws(() => lrsync.cadence(example, { division: 2 ** 32 + 4 }), errorAt("E_CADENCE_DIVISION", 1, 1));
  assert.throws(() => lrsync.cadence(fixture("canonical/tempo_cadence_meter"), { division: 3 }),
    errorAt("E_CADENCE_METER", 5, 18));
  assert.throws(() => lrsync.validate('lrsync v1\nsection verse\nl1 000000..001000 "😀\ud800"\n'),
    errorAt("E_UTF8", 3, 24));
});

test("strict validation rejects warnings and preserves their positions", () => {
  const timing = fixture("malformed/parallel_section_same_layer");
  const warning = { code: "E_SYNC_OVERLAP", line: 4, column: 26 };
  assert.deepEqual(lrsync.validate(timing), { ok: true, warnings: [warning] });
  assert.throws(() => lrsync.validate(timing, { strict: true }),
    errorAt(warning.code, warning.line, warning.column, [warning]));
  assert.equal(lrsync.words(timing).value.lines[0].words[1].layer, "parallel");

  const future = fixture("forward/v9_unknown_statement");
  const forward = { code: "W_FORWARD_CONTENT", line: 1, column: 1 };
  assert.deepEqual(lrsync.validate(future), { ok: true, warnings: [forward] });
  assert.throws(() => lrsync.validate(future, { strict: true }), errorAt(forward.code, 1, 1, [forward]));
  assert.deepEqual(lrsync.fromJson(lrsync.toJson(future).value), { value: future, warnings: [forward] });
  assert.deepEqual(lrsync.words(future).value.meta, []);
});

test("read operations return the full warning list and promote its first warning in strict mode", () => {
  const input = fixture("malformed/parallel_section_same_layer").replace("lrsync v1", "lrsync v9")
    + "zap future # preserve\n";
  const warnings = [
    { code: "E_SYNC_OVERLAP", line: 4, column: 26 },
    { code: "W_FORWARD_CONTENT", line: 1, column: 1 },
  ];
  const projection = lrsync.toJson(input).value;
  const operations = [
    (options) => lrsync.validate(input, options),
    (options) => lrsync.canonicalize(input, options),
    (options) => lrsync.toJson(input, options),
    (options) => lrsync.fromJson(projection, options),
    (options) => lrsync.words(input, options),
    (options) => lrsync.cadence(input, { division: 3, ...options }),
  ];
  for (const operation of operations) {
    assert.deepEqual(operation().warnings, warnings);
    assert.throws(() => operation({ strict: true }), errorAt("E_SYNC_OVERLAP", 4, 26, warnings));
  }
});

test("forward words retain source metadata, known rows, and ASCII space boundaries", () => {
  const input = 'lrsync v9\nmeta title "Mist"\nmeta agent "Lio"\nmeta words "2"\nsection verse\nl1 000000..001000 "霧鈴 搖翅"\n'
    + 'tempo 000000 74 4/4\nzap future\n';
  const { value, warnings } = lrsync.words(input);
  assert.deepEqual(warnings, [{ code: "W_FORWARD_CONTENT", line: 1, column: 1 }]);
  assert.deepEqual(value.meta, [
    { key: "title", value: "Mist" },
    { key: "agent", value: "Lio" },
    { key: "words", value: "2" },
  ]);
  assert.deepEqual(value.tempo, [{ kind: "tempo", start: 0, bpm: "74", meter: "4/4" }]);
  assert.deepEqual(value.sections, ["verse"]);
  assert.equal(value.lines[0].label, "l1");
  assert.deepEqual(value.lines[0].words.map((word) => word.text), ["霧鈴", "搖翅"]);
});

test("words keep parallel and kept timing only on the explicitly bound target", () => {
  const [kept, proposal] = lrsync.words(fixture("canonical/tempo_kept")).value.lines;
  assert.equal(kept.kept, true);
  assert.equal(proposal.kept, undefined);
  assert.equal(kept.words[0].layer, "lead");
  assert.equal(kept.words[0].kept, true);
  assert.equal(kept.words[2].kept, undefined);
  assert.deepEqual(kept.words[1], {
    index: 2, text: "one", charStart: 2, charEnd: 5, utf16Start: 2, utf16End: 5,
    slices: [
      { index: 1, text: "o", utf16Start: 2, utf16End: 3, start: 100, end: 150, kept: true, layer: "parallel" },
      { index: 2, text: "ne", utf16Start: 3, utf16End: 5, start: 150, end: 200, confidence: ".04", layer: "parallel" },
    ],
    sliceEnvelopes: [{ layer: "parallel", start: 100, end: 200 }],
  });
  assert.deepEqual(lrsync.words(fixture("canonical/parallel_section_layers")).value.lines[2].words
    .map((word) => word.layer), ["lead", "parallel", "lead"]);
});

test("word offsets count scalars and slices preserve Unicode and sparse coverage", () => {
  const input = 'lrsync v1\nsection verse\nl1 000000..001000 "  👩‍💻  café au élan  "\n'
    + 'slices l1.1 "👩" "‍💻"\nsync l1 1.2=000100..000200 3:000300..000400(.01)\n';
  const { text, words } = lrsync.words(input).value.lines[0];
  assert.equal(text, "  👩‍💻  café au élan  ");
  assert.deepEqual(words, [
    { index: 1, text: "👩‍💻", charStart: 2, charEnd: 5, utf16Start: 2, utf16End: 7, slices: [
      { index: 1, text: "👩", utf16Start: 2, utf16End: 4 },
      { index: 2, text: "‍💻", utf16Start: 4, utf16End: 7, start: 100, end: 200, kept: true, layer: "lead" },
    ], sliceEnvelopes: [{ layer: "lead", start: 100, end: 200 }] },
    { index: 2, text: "café au", charStart: 7, charEnd: 14, utf16Start: 9, utf16End: 16 },
    { index: 3, text: "élan", charStart: 15, charEnd: 20, utf16Start: 17, utf16End: 22,
      start: 300, end: 400, confidence: ".01", layer: "lead" },
  ]);
  assert.equal(Array.from(text).slice(words[0].charStart, words[0].charEnd).join(""), words[0].text);
  assert.notEqual(text.slice(words[0].charStart, words[0].charEnd), words[0].text);
  for (const word of words) {
    for (const unit of [word, ...(word.slices ?? [])]) {
      assert.equal(text.slice(unit.utf16Start, unit.utf16End), unit.text);
    }
  }
});

test("each canonical line has exactly its §9 words at the advertised scalar offsets", () => {
  const names = readdirSync(new URL("canonical/", fixtures)).filter((name) => name.endsWith(".lrsync"));
  assert.ok(names.length > 0);
  for (const name of names) {
    const input = fixture(`canonical/${name.slice(0, -".lrsync".length)}`);
    const view = lrsync.words(input).value;
    const projection = JSON.parse(lrsync.toJson(input).value);
    const lines = projection.rows.filter((row) => row.kind === "line");
    assert.equal(view.lines.length, lines.length, name);
    let total = 0;
    for (const [index, line] of view.lines.entries()) {
      const context = `${name}, ${line.label}`;
      assert.equal(line.label, lines[index].label, context);
      assert.equal(line.text, lines[index].text, context);
      const expected = lines[index].text.match(/[^ ]+/gu) ?? [];
      const scalars = Array.from(line.text);
      assert.deepEqual(line.words.map((word) => word.text), expected, context);
      for (const [offset, word] of line.words.entries()) {
        assert.equal(word.index, offset + 1, context);
        assert.equal(scalars.slice(word.charStart, word.charEnd).join(""), word.text, context);
        for (const unit of [word, ...(word.slices ?? [])]) {
          assert.equal(line.text.slice(unit.utf16Start, unit.utf16End), unit.text, context);
        }
      }
      total += line.words.length;
    }
    assert.equal(String(total), projection.meta.find(({ key }) => key === "words").value, name);
  }
});

test("word envelopes independently match the first and last bound slice on each layer", () => {
  const input = 'lrsync v1\nsection verse\nl1 000000..001000 "abcd ef gh"\n'
    + 'slices l1.1 "a" "b" "c" "d"\nslices l1.2 "e" "f"\nslices l1.3 "g" "h"\n'
    + 'sync l1 1.1:000500..000600 1.2:000100..000200 1.4=000300..000400 2:000700..000800\n'
    + 'expr l1.2 +adlib\n';
  const mixed = input.replace("expr l1.2 +adlib", "expr l1.1.2 +adlib l1.2 +adlib");
  for (const source of [input, mixed]) {
    const { value, warnings } = lrsync.words(source);
    assert.ok(warnings.some(({ code }) => code === "E_SYNC_OVERLAP"));
    const units = value.lines[0].words;
    assert.equal(units[0].start, undefined);
    for (const word of units) {
      const expected = ["lead", "parallel"].flatMap((layer) => {
        const bound = word.slices.filter((slice) => slice.layer === layer);
        return bound.length ? [{ layer, start: bound[0].start, end: bound.at(-1).end }] : [];
      });
      assert.deepEqual(word.sliceEnvelopes, expected.length ? expected : undefined);
    }
  }
  assert.deepEqual(lrsync.words(mixed).value.lines[0].words[0].sliceEnvelopes, [
    { layer: "lead", start: 500, end: 400 },
    { layer: "parallel", start: 100, end: 200 },
  ]);
});

function runNative(command, path, ...args) {
  const result = spawnSync(native, [command, fileURLToPath(path), ...args], { encoding: "utf8" });
  if (result.error) throw result.error;
  return result;
}

const seams = new URL("../../spec/examples/seams-of-dreams.lrsync", import.meta.url);
const canonicalFixture = (name) => new URL(`canonical/${name}.lrsync`, fixtures);
const sparse = canonicalFixture("retime_sparse");
const lyricBytes = (text) => lrsync.words(text).value.lines.map((line) => Buffer.from(line.text));

function retimeArgs(pointer, start, end, options, lexeme) {
  const time = (value) => String(value).padStart(6, "0");
  const args = [pointer, lexeme ?? `${time(start)}..${time(end)}`];
  if (options.kept !== undefined) args.push(options.kept ? "--kept" : "--proposal");
  if (options.confidence !== undefined) args.push("--confidence", options.confidence);
  if (options.growLine) args.push("--grow-line");
  if (options.strict) args.push("--strict");
  return args;
}

test("retime writes byte-identical native and wasm edits", async (t) => {
  const cases = [
    ["bound word", seams, "l1.3", 12850, 13000, {}, [["3:012800..013000", "3:012850..013000"]]],
    ["canonical input keeps the previous result", canonicalFixture("seams-of-dreams"), "l1.3", 12850, 13000, {}, [
      ["3:012800..013000", "3:012850..013000"],
    ]],
    ["new sync row", canonicalFixture("minimal"), "l1.2", 800, 1100, {}, [[
      '"Hello world"\n', '"Hello world"\nsync l1 2:000800..001100\n',
    ]]],
    ["bind unbound word in target order", sparse, "l1.2", 200, 500, {}, [[
      "1=000100..000200 3:", "1=000100..000200 2:000200..000500 3:",
    ]]],
    ["new slice binding creates a sync row in numeric line order", sparse, "l2.2.2", 1600, 1700, {}, [[
      "sync l10 ", "sync l2 2.2:001600..001700\nsync l10 ",
    ]]],
    ["grow a kept line", sparse, "l1.1", 50, 200, { growLine: true }, [
      ["l1 =000100..001000", "l1 =000050..001000"], ["1=000100..000200", "1=000050..000200"],
    ]],
    ["grow the line for a new slice", sparse, "l2.2.2", 1150, 1300, { growLine: true }, [
      ["l2 001200..002000", "l2 001150..002000"], ["sync l10 ", "sync l2 2.2:001150..001300\nsync l10 "],
    ]],
    ["preserve proposal confidence by default", seams, "l1.6", 13410, 13700, {}, [[
      "6:013400..013700(.91)", "6:013410..013700(.91)",
    ]]],
    ["slice", seams, "l2.8.2", 18025, 18290, {}, [["8.2=018000..018300", "8.2=018025..018290"]]],
    ["line", seams, "l1", 12300, 15100, {}, [["l1 012400..015100", "l1 012300..015100"]]],
    ["keep same range", seams, "l1.6", 13400, 13700, { kept: true }, [[
      "6:013400..013700(.91)", "6=013400..013700",
    ]]],
    ["proposal with confidence", seams, "l1.1", 12400, 12600, { kept: false, confidence: ".64" }, [[
      "1=012400..012600", "1:012400..012600(.64)",
    ]]],
    ["proposal without confidence", seams, "l1.6", 13400, 13700, { kept: false }, [[
      "6:013400..013700(.91)", "6:013400..013700",
    ]]],
    ["keep a line without confidence", seams, "l1", 12400, 15100, { kept: true }, [
      ["l1 012400..015100", "l1 =012400..015100"],
      ['" .98\nl2 ', '"\nl2 '],
    ]],
    ["grow line at first word", seams, "l1.1", 12300, 12600, { growLine: true }, [
      ["l1 012400..015100", "l1 012300..015100"], ["1=012400..012600", "1=012300..012600"],
    ]],
    ["grow line at last word", seams, "l1.11", 14700, 15200, { growLine: true }, [
      ["l1 012400..015100", "l1 012400..015200"], ["11:014700..015100", "11:014700..015200"],
    ]],
    ["parallel-layer word", canonicalFixture("parallel_section_layers"), "l3.2", 2250, 2800, { strict: true }, [[
      "2:002000..002300", "2:002250..002800",
    ]]],
    ["same-layer overlap", seams, "l1.3", 12850, 13050, {}, [[
      "3:012800..013000", "3:012850..013050",
    ]], [{ code: "E_SYNC_OVERLAP", line: 23, column: 60 }]],
  ];
  for (const [name, path, pointer, start, end, options, replacements, warnings = []] of cases) {
    await t.test(name, () => {
      const source = readFileSync(path, "utf8");
      const expected = replacements.reduce((text, [before, after]) => {
        assert.ok(text.includes(before));
        return text.replace(before, after);
      }, source);
      const args = retimeArgs(pointer, start, end, options);
      const edited = lrsync.retime(source, { pointer, start, end, ...options });
      const result = runNative("retime", path, ...args);
      assert.equal(result.status, 0, result.stderr);
      assert.equal(result.stdout, edited.value);
      assert.equal(result.stderr, warnings.map(({ code, line, column }) => `warning: ${code} at ${line}:${column}\n`).join(""));
      assert.deepEqual(edited, { value: expected, warnings });
      assert.deepEqual(lrsync.validate(edited.value, { strict: warnings.length === 0 }), { ok: true, warnings });
      assert.deepEqual(lyricBytes(edited.value), lyricBytes(source));
    });
  }
});

const retimeSource = [
  "lrsync v1",
  "section verse",
  'l1 000100..001000 "\\u{6F}ne two" .98 # lyric note',
  "",
  "# cue between the lyric and the sync row: é",
  "sync l1 1:000100..000200 2:000300..000400",
  "",
].join("\n");
const firstWordEdit = { pointer: "l1.1", start: 125, end: 200 };

test("retime canonicalizes the first valid lyric row in place", () => {
  const edited = lrsync.retime(retimeSource, { pointer: "l1", start: 50, end: 1000 });
  assert.deepEqual(edited, {
    value: retimeSource.replace('000100..001000 "\\u{6F}ne two" .98', '000050..001000 "one two" .98'),
    warnings: [],
  });
});

test("retime with growLine keeps inline comments on both replaced rows", () => {
  const source = retimeSource.replace("2:000300..000400", "2:000300..000400 # café 🌙");
  const edited = lrsync.retime(source, { ...firstWordEdit, start: 50, growLine: true });
  assert.deepEqual(edited, {
    value: source
      .replace('l1 000100..001000 "\\u{6F}ne two"', 'l1 000050..001000 "one two"')
      .replace("1:000100..000200", "1:000050..000200"),
    warnings: [],
  });
});

test("retime rejects a lyric row directly after the header and still rejects a BOM", () => {
  const noSection = 'lrsync v1\nl1 000100..001000 "one two"\n';
  assert.throws(() => lrsync.retime(noSection, firstWordEdit), errorAt("E_SECTION", 2, 1));
  assert.throws(() => lrsync.retime("\uFEFF" + retimeSource, firstWordEdit), errorAt("E_BOM", 1, 1));
});

test("retime with a final LF changes only the last row, preserving comments and blank lines", () => {
  const edited = lrsync.retime(retimeSource, firstWordEdit);
  const before = retimeSource.split("\n");
  const after = edited.value.split("\n");
  assert.deepEqual(edited, { value: retimeSource.replace("1:000100..000200", "1:000125..000200"), warnings: [] });
  assert.deepEqual(after.flatMap((row, i) => row !== before[i] ? [i + 1] : []), [6]);
});

test("retime without a final LF retains the final-row diagnostic", () => {
  assert.throws(() => lrsync.retime(retimeSource.slice(0, -1), firstWordEdit), errorAt("E_FINAL_LF", 6, 42));
});

test("two retimes on different words preserve the first edit and all surrounding rows", () => {
  const first = lrsync.retime(retimeSource, firstWordEdit);
  const second = lrsync.retime(first.value, { pointer: "l1.2", start: 325, end: 400 });
  assert.deepEqual(second, {
    value: retimeSource.replace("1:000100..000200 2:000300..000400", "1:000125..000200 2:000325..000400"),
    warnings: [],
  });
});

test("retime reports matching native and wasm diagnostics at request or edited DSL positions", () => {
  const overlap = { code: "E_SYNC_OVERLAP", line: 23, column: 60 };
  const cases = [
    ["l999", 0, 100, {}, ["E_POINTER", 1, 1]],
    ["l1.1..l1.2", 0, 100, {}, ["E_POINTER", 1, 1]],
    ["verse_1", 0, 100, {}, ["E_POINTER", 1, 1]],
    ["l1.1.2", 0, 100, {}, ["E_SLICE", 1, 1]],
    ["l1", -1, 100, {}, ["E_TIME", 1, 1], "-00001..000100"],
    ["l1", 200, 100, {}, ["E_RANGE", 1, 1]],
    ["l1", 12400, 15100, { kept: false, confidence: ".1" }, ["E_NUMBER", 1, 1]],
    ["l1", 12400, 15100, { kept: true, confidence: ".45" }, ["E_KEPT_CONFIDENCE", 1, 1]],
    ["l1", 12400, 15100, { confidence: ".45" }, ["E_RETIME_OPTIONS", 1, 1]],
    ["l1", 12400, 15100, { growLine: true }, ["E_RETIME_OPTIONS", 1, 1]],
    ["l1.1", 12300, 12600, {}, ["E_SYNC_OUTSIDE", 23, 9]],
    ["l1", 12500, 15100, {}, ["E_SYNC_OUTSIDE", 23, 9]],
    ["l2", 12300, 18740, {}, ["E_LINE_ORDER", 15, 4]],
    ["l2.8", 17700, 18740, {}, ["E_SYNC_GRAIN", 24, 145]],
    ["l1.3", 12850, 13050, { strict: true }, [overlap.code, overlap.line, overlap.column], undefined, [overlap]],
  ];
  for (const [pointer, start, end, options, [code, line, column], lexeme, warnings = []] of cases) {
    const args = retimeArgs(pointer, start, end, options, lexeme);
    const result = runNative("retime", seams, ...args);
    assert.equal(result.status, 1);
    assert.equal(result.stdout, "");
    const diagnostic = `${code} at ${line}:${column}`;
    assert.equal(result.stderr, `${warnings.length ? `warning: ${diagnostic}\n` : ""}error: ${diagnostic}\n`);
    assert.throws(() => lrsync.retime(example, { pointer, start, end, ...options }), errorAt(code, line, column, warnings));
  }
  assert.equal(readFileSync(seams, "utf8"), example);
});

test("retime rejects preserved forward content", () => {
  const path = new URL("forward/v9_unknown_statement.lrsync", fixtures);
  const source = readFileSync(path, "utf8");
  assert.throws(() => lrsync.retime(source, { pointer: "l1.1", start: 100, end: 200 }),
    errorAt("E_FORWARD_EDIT", 1, 1));
  const result = runNative("retime", path, "l1.1", "000100..000200");
  assert.equal(result.status, 1);
  assert.equal(result.stdout, "");
  assert.equal(result.stderr, "error: E_FORWARD_EDIT at 1:1\n");
});

test("edit rejects preserved forward content with the same error as retime", () => {
  const path = new URL("forward/v9_unknown_statement.lrsync", fixtures);
  const source = readFileSync(path, "utf8");
  const original = lrsync.words(source).value.lines[0].text;
  for (const text of [original, `${original} tiv`]) {
    assert.throws(() => lrsync.edit(source, { line: "l1", text }),
      errorAt("E_FORWARD_EDIT", 1, 1));
    const result = runNative("edit", path, "l1", text);
    assert.equal(result.status, 1);
    assert.equal(result.stdout, "");
    assert.equal(result.stderr, "error: E_FORWARD_EDIT at 1:1\n");
  }
});

test("an unmet minimum reader reports the required version", () => {
  const source = fixture("malformed/min_reader_unmet");
  assert.throws(() => lrsync.validate(source), (error) =>
    errorAt("E_VERSION", 3, 17)(error)
      && error.message === "E_VERSION at 3:17: the file needs a reader of version 2");
});

test("strict retime can fix a timing warning", () => {
  const path = new URL("malformed/parallel_section_same_layer.lrsync", fixtures);
  const source = readFileSync(path, "utf8");
  assert.equal(lrsync.validate(source).warnings.length, 1);
  const edited = lrsync.retime(source, { pointer: "l1.2", start: 700, end: 800, strict: true });
  const result = runNative("retime", path, "l1.2", "000700..000800", "--strict");
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout, edited.value);
  assert.deepEqual(edited, {
    value: source.replace("2:000000..000300", "2:000700..000800"),
    warnings: [],
  });
  assert.deepEqual(lrsync.validate(edited.value, { strict: true }), { ok: true, warnings: [] });
  assert.deepEqual(lyricBytes(edited.value), lyricBytes(source));
});

const editSource = [
  "lrsync v1",
  'meta words "5" # count',
  "",
  "section verse",
  'l1 =000000..001000 "\\u{0076}oro neli zef" # lyric',
  'l7 001000..002000 "goru sivo"',
  "",
  "sync l1 1=000000..000400 2:000100..000300(.77) 3:000400..000600 # timing",
  "sync l7 2=001000..001100# other line",
  "expr l1.1 +accent l1.2..l1.3 +backing # marks",
  "rel rhyme pair l1.1 l1.3..l7.1",
  "stage group l7.2 l1.1 l1.2..l1.3 ~drift",
  "",
  "",
].join("\n");

test("edit aligns corrected and inserted words, preserving timing, references and other bytes", () => {
  const result = lrsync.edit(editSource, { line: "l1", text: "vora gári😀 neli zef", strict: true });
  const expected = editSource
    .replace('words "5"', 'words "6"')
    .replace("\\u{0076}oro neli zef", "vora gári😀 neli zef")
    .replace("2:000100..000300(.77) 3:", "3:000100..000300(.77) 4:")
    .replaceAll("l1.2..l1.3", "l1.3..l1.4")
    .replace("l1.3..l7.1", "l1.4..l7.1");
  assert.deepEqual(result, { value: expected, warnings: [] });
  assert.deepEqual(lrsync.words(result.value).value.lines[0].words.map((word) => [
    word.text, word.start, word.end, word.kept, word.confidence, word.layer,
  ]), [
    ["vora", 0, 400, true, undefined, "lead"],
    ["gári😀", undefined, undefined, undefined, undefined, undefined],
    ["neli", 100, 300, undefined, ".77", "parallel"],
    ["zef", 400, 600, undefined, undefined, "parallel"],
  ]);
  const canonical = lrsync.canonicalize(result.value, { strict: true });
  assert.deepEqual(lrsync.fromJson(lrsync.toJson(result.value).value), canonical);
  assert.deepEqual(lrsync.validate(canonical.value, { strict: true }), { ok: true, warnings: [] });
});

test("edit removes bindings and shrinks spans inward, collapsing one-word spans", () => {
  const result = lrsync.edit(editSource, { line: "l1", text: "voro zef" });
  assert.deepEqual(result, {
    value: editSource
      .replace('words "5"', 'words "4"')
      .replace("\\u{0076}oro neli zef", "voro zef")
      .replace(" 2:000100..000300(.77) 3:", " 2:")
      .replaceAll("l1.2..l1.3", "l1.2")
      .replace("l1.3..l7.1", "l1.2..l7.1"),
    warnings: [{ code: "W_EDIT_DROPPED", line: 8, column: 26, dropped: { kind: "sync", pointer: "l1.2" } }],
  });
});

test("strict edit promotes the itemized drop warning and retains all drops", () => {
  const input = [
    "lrsync v1",
    "section verse",
    'l1 000000..001000 "voro neli zef"',
    "sync l1 2:000100..000300(.77)",
    "rel rhyme pair l1 l1.2 l1.3",
    "stage group l1 l1.2",
    "",
  ].join("\n");
  const options = { line: "l1", text: "voro zef" };
  const warnings = [
    { code: "W_EDIT_DROPPED", line: 4, column: 9, dropped: { kind: "sync", pointer: "l1.2" } },
    { code: "W_EDIT_DROPPED", line: 5, column: 19, dropped: { kind: "rel", pointer: "l1.2" } },
    { code: "W_EDIT_DROPPED", line: 6, column: 16, dropped: { kind: "stage", pointer: "l1.2" } },
  ];
  const result = lrsync.edit(input, options);
  assert.deepEqual(result.warnings, warnings);
  assert.deepEqual(lrsync.validate(result.value).warnings, []);
  assert.throws(() => lrsync.edit(input, { ...options, strict: true }), (error) => {
    assert.deepEqual(error.dropped, warnings[0].dropped);
    return errorAt("W_EDIT_DROPPED", 4, 9, warnings)(error);
  });
});

test("edit refuses invalid requests and leaves the original bytes available", () => {
  const original = Buffer.from(editSource);
  for (const [line, text, code] of [
    ["l1", "neli zef", "E_EDIT_REFERENCE"],
    ["l1.1", "voro", "E_POINTER"],
    ["l8", "voro", "E_POINTER"],
    ["l1", "neli\nzef", "E_EDIT_TEXT"],
    ["l1", "\ud800", "E_EDIT_TEXT"],
    ["l1", 5, "E_EDIT_TEXT"],
  ]) {
    assert.throws(() => lrsync.edit(editSource, { line, text }), errorAt(code, 1, 1));
  }
  assert.throws(() => lrsync.edit(editSource, { line: "l1", text: "voro \u4e00 zef" }),
    errorAt("E_BOUNDARIES", 8, 9));
  const sliced = editSource.replace("\nsync l1 ", '\nslices l1.2 "ne" "li"\nsync l1 ');
  assert.throws(() => lrsync.edit(sliced, { line: "l1", text: "voro nelu zef" }),
    errorAt("E_EDIT_REFERENCE", 1, 1));
  assert.deepEqual(lrsync.edit(editSource, { line: "l1", text: "voro neli zef" }),
    { value: original.toString(), warnings: [] });
  const noCount = editSource.replace('meta words "5" # count\n', "");
  assert.deepEqual(lrsync.edit(noCount, { line: "l1", text: "voro neli zef" }),
    { value: noCount, warnings: [] });
  assert.ok(lrsync.edit(noCount, { line: "l1", text: "vora neli zef" }).value
    .startsWith('lrsync v1\nmeta words "5"\n\n'));
});

test("edit matches the CLI and uses the strict option", () => {
  const path = canonicalFixture("empty_line");
  const source = readFileSync(path, "utf8");
  const result = runNative("edit", path, "l1", "vezu 😀", "--strict");
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stderr, "");
  assert.deepEqual(lrsync.edit(source, { line: "l1", text: "vezu 😀", strict: true }),
    { value: result.stdout, warnings: [] });
  const literalFlag = runNative("edit", path, "l1", "--strict");
  assert.equal(literalFlag.status, 0, literalFlag.stderr);
  assert.ok(literalFlag.stdout.includes('"--strict"'));
  const invalid = runNative("edit", path, "l1", "neli\nzef");
  assert.equal(invalid.status, 1);
  assert.equal(invalid.stdout, "");
  assert.equal(invalid.stderr, "error: E_EDIT_TEXT at 1:1\n");
  assert.equal(readFileSync(path, "utf8"), source);

  const overlap = editSource.replace("+backing", "+swell");
  const warning = { code: "E_SYNC_OVERLAP", line: 8, column: 26 };
  const options = { line: "l1", text: "vora neli zef" };
  assert.deepEqual(lrsync.edit(overlap, options).warnings, [warning]);
  assert.throws(() => lrsync.edit(overlap, { ...options, strict: true }),
    errorAt(warning.code, warning.line, warning.column, [warning]));
});

test("the ABI checks byte limits before accepting a buffer and can recover", async () => {
  const mib = 1024 * 1024;
  const { instance } = await WebAssembly.instantiate(readFileSync(wasm), {});
  const { memory, lrsync_input, lrsync_run, lrsync_output } = instance.exports;
  function result(option) {
    const length = lrsync_run(option);
    return JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer, lrsync_output(), length)));
  }
  for (const [operation, limit] of [[0, mib], [3, 64 * mib], [4, mib], [6, mib + 16_416], [7, mib + 32_775], [9, 2 * mib]]) {
    assert.equal(lrsync_input(operation, limit + 1), 0);
    assert.deepEqual(result(0), { ok: false, error: { code: "E_PAYLOAD_LIMIT", line: 1, column: 1 }, warnings: [] });
  }
  assert.equal(lrsync_input(0, 1) > 0, true);
  const input = lrsync_input(3, 1);
  new Uint8Array(memory.buffer, input, 1)[0] = 0xff;
  assert.deepEqual(result(0), { ok: false, error: { code: "E_UTF8", line: 1, column: 1 }, warnings: [] });
  assert.deepEqual(result(0), { ok: false, error: { code: "E_WASM_INPUT", line: 1, column: 1 }, warnings: [] });
  assert.equal(lrsync_input(10, 0), 0); // 7 is edit, 8 is from-lyrics, 9 is retime-many: 10 is the first unknown operation
  assert.deepEqual(result(0), { ok: false, error: { code: "E_WASM_OPERATION", line: 1, column: 1 }, warnings: [] });
  function rawRequest(operation, request) {
    const bytes = new TextEncoder().encode(request);
    const input = lrsync_input(operation, bytes.length);
    assert.ok(input);
    new Uint8Array(memory.buffer, input, bytes.length).set(bytes);
    return result(0);
  }
  const rawRetime = (request) => rawRequest(6, request);
  const rawEdit = (request) => rawRequest(7, request);
  const failure = (code) => ({ ok: false, error: { code, line: 1, column: 1 }, warnings: [] });
  assert.deepEqual(rawEdit("l1\n"), failure("E_WASM_INPUT"));
  assert.deepEqual(rawEdit("l1\n01\nz"), failure("E_WASM_INPUT"));
  assert.deepEqual(rawEdit("l1\n4\nzef"), failure("E_WASM_INPUT"));
  assert.deepEqual(rawEdit("l1\n16385\n"), failure("E_PAYLOAD_LIMIT"));
  assert.deepEqual(rawRetime("l1\n"), { ok: false, error: { code: "E_WASM_INPUT", line: 1, column: 1 }, warnings: [] });
  const minimal = fixture("canonical/minimal");
  const sync = "sync l1 1:000100..000200";
  const bound = minimal + sync + "\n";
  const padded = bound + "#\n".repeat(Math.floor((mib - bound.length) / 2))
    + ((mib - bound.length) % 2 ? "\n" : "");
  assert.equal(padded.length, mib);
  const header = "l1.1\n000125..000200\n\n";
  const value = padded.replace("1:000100..000200", "1:000125..000200");
  assert.deepEqual(rawRetime(header + padded), { ok: true, warnings: [], value });
  assert.deepEqual(rawRetime(header + padded + "\n"), { ok: false, error: { code: "E_PAYLOAD_LIMIT", line: 1, column: 1 }, warnings: [] });
  const unbound = padded.replace(sync, "#".padEnd(sync.length, "x"));
  assert.equal(unbound.length, mib);
  assert.deepEqual(rawRetime(header + unbound), { ok: false, error: { code: "E_PAYLOAD_LIMIT", line: 1, column: 1 }, warnings: [] });
  assert.deepEqual(rawRetime("l".repeat(16_416) + header + minimal), { ok: false,
    error: { code: "E_PAYLOAD_LIMIT", line: 1, column: 1 }, warnings: [] });
  const fullEditRequest = "l1\n11\ngári z😀" + padded;
  const fullEditResult = rawEdit(fullEditRequest);
  assert.equal(fullEditResult.ok, true);
  assert.ok(fullEditResult.value.includes('"gári z😀"'));
  assert.deepEqual(rawEdit(fullEditRequest + "\n"), failure("E_PAYLOAD_LIMIT"));
  assert.throws(() => lrsync.words("é".repeat(mib / 2 + 1)), errorAt("E_PAYLOAD_LIMIT", 1, 1));
  assert.deepEqual(lrsync.fromJson(" ".repeat(mib) + lrsync.toJson(example).value), lrsync.canonicalize(example));
  assert.deepEqual(lrsync.validate(example), { ok: true, warnings: [] });
});

test("retimeMany matches sequential retime, handles empty batches, and rejects atomically", () => {
  const source = [
    "lrsync v1",
    "section verse",
    'l1 000100..001000 "velvet lantern" .95 # line note',
    'l2 "copper glow"',
    'l10 002000..003000 "amber dusk"',
    'slices l1.2 "lan" "tern"',
    "sync l1 1:000100..000400(.80) 2.1:000450..000650 2.2:000650..000900 # sync note",
    "sync l10 1:002100..002400",
    "expr l1.1 +accent",
    "",
  ].join("\n");
  assert.deepEqual(lrsync.retimeMany(source, []), { value: source, warnings: [] });

  const batch = [
    { pointer: "l1.1", start: 50, end: 400, kept: true, growLine: true },
    { pointer: "l1.2.1", start: 420, end: 660, kept: true },
    { pointer: "l1.2.2", start: 660, end: 1050, kept: true, growLine: true },
    { pointer: "l2.2", start: 1400, end: 1700, kept: true, growLine: true },
    { pointer: "l2.1", start: 1100, end: 1350, kept: true, growLine: true },
    { pointer: "l10.2", start: 2500, end: 2900, kept: false, confidence: ".72" },
  ];
  let stepped = source;
  for (const change of batch) stepped = lrsync.retime(stepped, change).value;
  const batched = lrsync.retimeMany(source, batch, { strict: true });
  assert.deepEqual(batched, { value: stepped, warnings: [] });

  // Strict mode rejects warnings produced by the final state.
  const overlapBatch = [
    { pointer: "l1.1", start: 100, end: 500, kept: true },
    { pointer: "l1.2.1", start: 450, end: 650, kept: true },
  ];
  const nonStrict = lrsync.retimeMany(source, overlapBatch);
  assert.equal(nonStrict.warnings[0]?.code, "E_SYNC_OVERLAP");
  assert.throws(() => lrsync.retimeMany(source, overlapBatch, { strict: true }),
    errorAt("E_SYNC_OVERLAP", nonStrict.warnings[0].line, nonStrict.warnings[0].column, nonStrict.warnings));

  // Request validation errors report at 1:1.
  assert.throws(() => lrsync.retimeMany(source, "bad"), errorAt("E_WASM_INPUT", 1, 1));
  assert.throws(() => lrsync.retimeMany(source, [{ pointer: "l99.1", start: 100, end: 200 }]), errorAt("E_POINTER", 1, 1));
  assert.throws(() => lrsync.retimeMany(source, [{ pointer: "l1.1", start: 200, end: 100 }]), errorAt("E_RANGE", 1, 1));
});

test("untimed lyrics survive every WASM operation and keep exact authored text", () => {
  const title = "Ziv 😀\nMep";
  const lyric = '  ziv😀 (mep) \n\n\nnuv\\# "gaf"\n';
  const built = lrsync.fromLyrics(lyric, { title });
  assert.deepEqual(built, {
    value: [
      "lrsync v1", 'meta title "Ziv 😀\\nMep"', 'meta words "4"',
      "section s1", 'l1 "  ziv😀 (mep) "', "section s2", 'l2 "nuv\\\\# \\"gaf\\""', "",
    ].join("\n"),
    warnings: [],
  });
  const nativeBuilt = spawnSync(native, ["from-lyrics", "--title", title], { input: lyric, encoding: "utf8" });
  assert.equal(nativeBuilt.status, 0, nativeBuilt.stderr);
  assert.equal(nativeBuilt.stdout, built.value);

  const text = built.value + "tempo 000000 120 4/4\n";
  assert.deepEqual(lrsync.validate(text, { strict: true }), { ok: true, warnings: [] });
  assert.deepEqual(lrsync.canonicalize(text), { value: text, warnings: [] });
  const { value: projection } = lrsync.toJson(text);
  const lines = JSON.parse(projection).rows.filter((row) => row.kind === "line");
  assert.deepEqual(lines, [
    { kind: "line", label: "l1", text: "  ziv😀 (mep) " },
    { kind: "line", label: "l2", text: 'nuv\\# "gaf"' },
  ]);
  assert.deepEqual(lrsync.fromJson(projection), { value: text, warnings: [] });
  const [line] = lrsync.words(text).value.lines;
  assert.equal(line.text, lines[0].text);
  assert.equal("start" in line, false);
  assert.equal("end" in line, false);
  assert.equal("start" in line.words[0], false);
  assert.equal(line.words[0].utf16End, 7);
  assert.deepEqual(lrsync.cadence(text), { value: { hasTempoMap: true, rows: [] }, warnings: [] });

  const edit = { pointer: "l2.1", start: 38000, end: 38200, kept: true };
  assert.throws(() => lrsync.retime(text, edit), errorAt("E_SYNC_OUTSIDE", 9, 6));
  const hook = lrsync.retime(text, { ...edit, growLine: true });
  assert.deepEqual(hook, {
    value: text.replace('l2 "', 'l2 038000..038200 "') + "sync l2 1=038000..038200\n",
    warnings: [],
  });
  const early = { pointer: "l1.1", start: 120, end: 190, growLine: true };
  assert.throws(() => lrsync.retime(hook.value, { ...early, start: 40000, end: 40100 }),
    errorAt("E_LINE_ORDER", 7, 4));
  const both = lrsync.retime(hook.value, early);
  assert.equal(both.value, hook.value
    .replace('l1 "', 'l1 000120..000190 "')
    .replace("sync l2", "sync l1 1:000120..000190\nsync l2"));
  assert.deepEqual(lrsync.cadence(both.value).value.rows.map((row) => row.pointer), ["l1.1", "l2.1"]);
});

test("fromLyrics reports lyric coordinates and the forbidden code point", () => {
  assert.throws(() => lrsync.fromLyrics("\n\n"), errorAt("E_LYRIC_EMPTY", 1, 1));
  assert.throws(() => lrsync.fromLyrics("ziv\n\n  "), errorAt("E_LYRIC_ROW", 3, 1));
  assert.throws(() => lrsync.fromLyrics("ziv\n\n😀\u0000"), (error) => {
    errorAt("E_CONTROL", 3, 2)(error);
    assert.equal(error.scalar, "U+0000");
    assert.equal(error.message, "E_CONTROL at 3:2: U+0000");
    return true;
  });
  assert.throws(() => lrsync.fromLyrics("ziv\nmep\r"), errorAt("E_LINE_ENDING", 2, 4));
  assert.throws(() => lrsync.fromLyrics("ziv", { title: "\ud800" }), errorAt("E_UTF8", 1, 1));
  assert.throws(() => lrsync.fromLyrics("ziv", { title: false }), errorAt("E_WASM_INPUT", 1, 1));
  assert.match(lrsync.fromLyrics("ziv", { title: "" }).value, /^lrsync v1\nmeta title ""\n/);
});

test("fromLyrics rejects raw bidi in the title at its scalar column", () => {
  assert.throws(() => lrsync.fromLyrics("ziv", { title: "😀\u202eb" }), (error) => {
    errorAt("E_CONTROL", 1, 2)(error);
    assert.equal(error.scalar, "U+202E");
    return true;
  });
});

test("ABI op 8 decodes the title's byte length and rejects a truncated prefix", async () => {
  const { instance } = await WebAssembly.instantiate(readFileSync(wasm), {});
  const { memory, lrsync_input, lrsync_run, lrsync_output } = instance.exports;
  function run(option, input) {
    const bytes = new TextEncoder().encode(input);
    const address = lrsync_input(8, bytes.length);
    assert.ok(address);
    new Uint8Array(memory.buffer, address, bytes.length).set(bytes);
    const length = lrsync_run(option);
    return JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer, lrsync_output(), length)));
  }
  assert.deepEqual(run(11, "ziv"), {
    ok: false, error: { code: "E_WASM_INPUT", line: 1, column: 1 }, warnings: [],
  });
  const built = lrsync.fromLyrics("ziv", { title: "é\n" });
  assert.deepEqual(run(4, "é\nziv"), { ok: true, ...built });
});

test("the loader handles a fetch URL and reports loader failures consistently", async () => {
  const fetched = await loadLrsync(new URL(`data:application/wasm;base64,${readFileSync(wasm).toString("base64")}`));
  assert.deepEqual(fetched.validate(example), { ok: true, warnings: [] });
  await assert.rejects(loadLrsync(new URL("data:application/wasm,invalid")), errorAt("E_WASM_LOAD", 1, 1));
});

test("v1 voice projections and ordered calls agree with native", () => {
  for (const name of ["a", "b", "c", "c_fallback", "d", "e", "f", "g", "h", "call_response"]) {
    const path = fileURLToPath(new URL(`canonical/voice_${name}.lrsync`, fixtures));
    const input = readFileSync(path, "utf8");
    assert.ok(input.startsWith("lrsync v1\n"));
    const { value } = lrsync.toJson(input, { strict: true });
    const nativeJson = spawnSync(native, ["to-json", path], { encoding: "utf8" });
    assert.equal(nativeJson.status, 0, nativeJson.stderr);
    assert.equal(value, nativeJson.stdout.trimEnd());
    assert.equal(lrsync.fromJson(value, { strict: true }).value, input);

    const nativeWords = spawnSync(native, ["words", path], { encoding: "utf8" });
    assert.equal(nativeWords.status, 0, nativeWords.stderr);
    const expected = JSON.parse(nativeWords.stdout);
    const actual = lrsync.words(input, { strict: true }).value;
    for (const key of ["voices", "voiceCredits", "fallbackVoice", "groupOrder", "styleGroups", "callResponses", "lineJustify", "localIntents"]) {
      assert.deepEqual(actual[key], expected[key], `${name} ${key}`);
    }
    assert.deepEqual(actual.lines.map(line => line.roleVoice), expected.lines.map(line => line.roleVoice));
  }
});
