# lrsync-core

Gate 0 Rust parser, canonical serializer, and CLI wrapper for LRSync payloads.

## CLI

Current Loop 1 commands:

```text
lrsync validate [--tier <core|expression|relation>] <path>
lrsync canonicalize <path>
lrsync to-json <path>
lrsync from-json <path>
lrsync cadence [--division <N>] [--json] <path>
lrsync words [--json] <path>
lrsync retime <path> <pointer> <start>..<end> [--kept | --proposal [--confidence <c>]] [--grow-line] [--strict]
```

`validate` accepts or rejects a payload. Without `--tier`, validation defaults
to Core-tier. `--tier expression` accepts the ratified line-scoped Expression
assignment grammar. `canonicalize` emits canonical DSL bytes. `to-json` emits
the lossless JSON projection described by `spec/lrsync-v1.schema.json`.
`from-json` imports Core-tier or Expression-tier projection bytes and emits
canonical DSL bytes.

`cadence` queries the nearest tempo step for each timed word or slice. It
defaults to four steps per quarter note and emits tab-separated rows or a JSON
result. Its grid and output are derived from the file under v1 §10.4.

## Use from a browser

Build with `cargo build --locked --offline --release --lib --target wasm32-unknown-unknown`
and serve the result at `./lrsync_core.wasm` relative to the page. With the
Seams of Dreams example selected in a file input, run this module code to
download the edited file.

```js
import { loadLrsync } from "./js/lrsync.mjs";
const lrsync = await loadLrsync("./lrsync_core.wasm");
const file = document.querySelector('input[type="file"]').files[0];
const text = await file.text();
const { value: { lines } } = lrsync.words(text, { strict: true });
const { label, words: [word] } = lines[0];
const { value } = lrsync.retime(text, { pointer: `${label}.${word.index}`, start: word.start + 25, end: word.end, kept: true, strict: true });
const href = URL.createObjectURL(new Blob([value], { type: "text/plain;charset=utf-8" }));
Object.assign(document.createElement("a"), { href, download: file.name }).click();
setTimeout(() => URL.revokeObjectURL(href), 1000);
```

`validate` returns `{ ok: true, warnings }`. Every other method returns
`{ value, warnings }`. All methods accept `strict`. A failure throws
`LrsyncError` with `code`, `line`, `column` and `warnings`. Strict mode makes
the first warning the error and retains the full list. `toJson` returns the
exact JSON projection as a string. Pass that string to `fromJson`.

Use a word's `charStart` and `charEnd` for Unicode scalar coordinates under
§10.5. Use a word or slice's `utf16Start` and `utf16End` to slice the decoded
line text in JavaScript. Starts are inclusive and ends are exclusive.
`sliceEnvelopes` gives the derived timing per layer for a word timed by slices.

`retime` takes a line, word or slice pointer and integer millisecond endpoints.
`kept: true` accepts the range, `kept: false` writes a proposal with optional
canonical confidence (e.g. `".91"`), and omitting `kept` preserves the status.
`growLine: true` lets a word or slice edit widen its line. The result is the
edited DSL string. Each replaced row is written in canonical form and keeps
its inline comment and any space before it byte for byte. Every other row
keeps its exact bytes, including comments, blank lines and the final LF.
A new `sync` row has no comment and is inserted before the first
higher-numbered `sync`, `expr`, `rel`, `stage` or `x-` row, or at the end if
none follows. Documents with preserved forward content fail with
`E_FORWARD_EDIT`. Diagnostics for a completed edit refer to the edited layout.

The raw wasm operation IDs are `0` validate, `1` canonicalize, `2` to-json, `3`
from-json, `4` words, `5` cadence and `6` retime. The raw UTF-8 JSON result is
`{ ok: true, warnings, value }` (with `value` omitted for validate) or
`{ ok: false, error, warnings }`. Diagnostics carry `code`, `line` and `column`,
with an optional `message`.
Input limits are 1 MiB of UTF-8 DSL and 64 MiB of UTF-8 JSON projection input.
The extra retime request fields have a 16,416-byte limit. See v1 §18 for the
raw calling convention and retime framing.

| Interface code | Meaning |
| --- | --- |
| `W_FORWARD_CONTENT` | Forward content was preserved |
| `E_WASM_INPUT` | Missing or malformed request input |
| `E_WASM_OPERATION` | Unknown raw wasm operation ID |
| `E_WASM_LOAD` | Failure loading or instantiating the wasm, or missing exports |
| `E_PAYLOAD_LIMIT` | An input or output byte limit was exceeded |
| `E_RETIME_OPTIONS` | Incompatible or invalid retime flags |

## Licensing

`lrsync-core`, the `lrsync` CLI wrapper, the WASM/JS bindings, the JSON schema, and Gate 0 code are dual-licensed under either MIT or Apache-2.0, at your option (`Copyright (c) 2026 A Wildenfree World, LLC`). See [`LICENSE-MIT`](LICENSE-MIT) and [`LICENSE-APACHE`](LICENSE-APACHE).

The LRSync v1 specification ([`../spec/v1.md`](../spec/v1.md)) is licensed separately under Creative Commons Attribution 4.0 International (`CC-BY-4.0`) unless stated otherwise. Files artists author in the `.lrsync` format belong solely to their authors.

The fixture corpus remains bundled for Gate 0 test and review work. It may move to CC0 at public publication; decide that at publication time.

`publish = false` remains set until public crate publication is explicitly approved.
