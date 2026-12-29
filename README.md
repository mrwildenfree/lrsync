# .lrsync

The open plain-text file format for choreographed lyrics — built on the lineage of `.lrc` with word and syllable timing, vocal delivery intent, rhyme relations, multi-voice attribution, and byte-exact vendor extensions.

- **Interactive walkthrough:** [wildenfree.com/tech/lrsync](https://wildenfree.com/tech/lrsync/) ([b.welll.io/lrsync](https://b.welll.io/lrsync))
- **Normative v1 specification:** [`spec/v1.md`](spec/v1.md)
- **JSON projection schema:** [`spec/lrsync-v1.schema.json`](spec/lrsync-v1.schema.json)
- **Worked example:** [`spec/examples/seams-of-dreams.lrsync`](spec/examples/seams-of-dreams.lrsync) (*“Seams of Dreams”* by Mr. Wildenfree®)
- **Reference core (Rust, CLI, WebAssembly/JS):** [`lrsync-core/`](lrsync-core/)
- **Authoring studio waitlist:** [wildenfree.com/tech/lrsync-studio](https://wildenfree.com/tech/lrsync-studio/)

## Repository layout

- `spec/v1.md` — Normative LRSync v1 specification (ABNF grammar, invariants, canonical byte rules, token registries, JSON projection, and carrier contract).
- `spec/lrsync-v1.schema.json` — JSON Schema for the lossless JSON projection.
- `spec/examples/seams-of-dreams.lrsync` — Machine-validated worked example.
- `lrsync-core/` — Dependency-light Rust reference parser, canonicalizer, validator, CLI wrapper, WebAssembly/JS bindings, and conformance test corpus.

## Quick start

Run the full conformance suite:

```bash
cargo test --manifest-path lrsync-core/Cargo.toml --locked
```

Validate or inspect a `.lrsync` file with the CLI:

```bash
cargo run --manifest-path lrsync-core/Cargo.toml -- validate spec/examples/seams-of-dreams.lrsync
cargo run --manifest-path lrsync-core/Cargo.toml -- canonicalize spec/examples/seams-of-dreams.lrsync
cargo run --manifest-path lrsync-core/Cargo.toml -- to-json spec/examples/seams-of-dreams.lrsync
```

See [`lrsync-core/README.md`](lrsync-core/README.md) for the full CLI and browser WebAssembly API.

## Licensing & ownership

- **Artist-authored `.lrsync` files** belong solely to their authors.
- **LRSync v1 specification (`spec/v1.md`)** is licensed under Creative Commons Attribution 4.0 International (`CC-BY-4.0`).
- **`lrsync-core`** (Rust crate, CLI wrapper, WebAssembly/JS bindings, and JSON schema) is dual-licensed under either [`MIT`](LICENSE-MIT) or [`Apache-2.0`](LICENSE-APACHE), at your option (`Copyright (c) 2026 A Wildenfree World, LLC`).

Stewarded by **Mr. Wildenfree®** · Published by **A Wildenfree World, LLC**.
