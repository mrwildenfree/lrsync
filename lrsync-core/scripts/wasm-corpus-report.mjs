import { readFileSync, readdirSync } from "node:fs";

const wasmPath = process.argv[2];

if (!wasmPath) {
  console.error("usage: node scripts/wasm-corpus-report.mjs <lrsync_core.wasm>");
  process.exit(2);
}

const wasmBytes = readFileSync(wasmPath);
const { instance } = await WebAssembly.instantiate(wasmBytes, {});
const { lrsync_corpus_report_len, lrsync_corpus_report_byte } = instance.exports;

if (
  typeof lrsync_corpus_report_len !== "function" ||
  typeof lrsync_corpus_report_byte !== "function"
) {
  console.error("error: lrsync corpus report exports missing");
  process.exit(1);
}

const length = lrsync_corpus_report_len();
const report = Buffer.alloc(length);

for (let index = 0; index < length; index += 1) {
  report[index] = lrsync_corpus_report_byte(index);
}

// Exercise the browser entry point against the independently checked corpus result.
const { memory, lrsync_cadence_input, lrsync_cadence_run, lrsync_cadence_output } =
  instance.exports;
const reportRows = report.toString("utf8").split("\n");
const decoder = new TextDecoder();
for (const cadenceFixture of [
  "canonical/tempo_kept.lrsync",
  "canonical/tempo_change_dense.lrsync",
  "canonical/tempo_change_short_bar.lrsync",
]) {
  const input = readFileSync(new URL(`../fixtures/${cadenceFixture}`, import.meta.url));
  const inputOffset = lrsync_cadence_input(input.length);
  new Uint8Array(memory.buffer, inputOffset, input.length).set(input);
  const outputLength = lrsync_cadence_run(4);
  const output = decoder.decode(
    new Uint8Array(memory.buffer, lrsync_cadence_output(), outputLength),
  );
  const cadenceRow = reportRows.find((row) =>
    row.startsWith(`canonical\t${cadenceFixture}\t`),
  );
  if (!cadenceRow?.split("\t").includes(`cadence(4)=${output}`)) {
    throw new Error(`Browser cadence output differs for ${cadenceFixture}`);
  }
}

const { lrsync_input, lrsync_run, lrsync_output } = instance.exports;
const canonical = new URL("../fixtures/canonical/", import.meta.url);
for (const name of readdirSync(canonical).filter((name) => name.endsWith(".lrsync"))) {
  const input = readFileSync(new URL(name, canonical));
  const inputOffset = lrsync_input(4, input.length);
  if (!inputOffset) throw new Error(`Browser words rejected input for ${name}`);
  new Uint8Array(memory.buffer, inputOffset, input.length).set(input);
  const outputLength = lrsync_run(0);
  const output = decoder.decode(new Uint8Array(memory.buffer, lrsync_output(), outputLength));
  const recorded = reportRows.find((row) => row.startsWith(`canonical\tcanonical/${name}\t`));
  const expected = recorded?.split("\twords=")[1];
  const valueStart = output.indexOf(',"value":');
  if (expected === undefined || valueStart < 0 || output.slice(valueStart + 9, -1) !== `${expected}\n`) {
    throw new Error(`Browser words output differs for ${name}`);
  }
}

process.stdout.write(report);
