const MIB = 1024 * 1024;
const VALIDATE = 0;
const CANONICALIZE = 1;
const TO_JSON = 2;
const FROM_JSON = 3;
const WORDS = 4;
const CADENCE = 5;
const RETIME = 6;
const EDIT = 7;
const EDIT_FIELD_LIMIT = 16_384;
const FROM_LYRICS = 8;
const RETIME_MANY = 9;
const CADENCE_STRICT = 2 ** 31;
const UNPAIRED_SURROGATE = /[\uD800-\uDFFF]/u;

function requestError(code) {
  return new LrsyncError({ code, line: 1, column: 1 });
}

function millisecondLexeme(value) {
  if (!Number.isInteger(value) || value < 0 || value > 999_999_999) {
    throw requestError("E_TIME");
  }
  return String(value).padStart(6, "0");
}

function prepareRetime({ pointer, start, end, kept, confidence, growLine = false }) {
  if (typeof pointer !== "string" || pointer.includes("\n") || UNPAIRED_SURROGATE.test(pointer)) {
    throw requestError("E_POINTER");
  }
  const range = `${millisecondLexeme(start)}..${millisecondLexeme(end)}`;
  if (kept !== undefined && typeof kept !== "boolean") throw requestError("E_RETIME_OPTIONS");
  if (confidence !== undefined) {
    if (kept === true) throw requestError("E_KEPT_CONFIDENCE");
    if (typeof confidence !== "string" || confidence.includes("\n") || UNPAIRED_SURROGATE.test(confidence)) {
      throw requestError("E_NUMBER");
    }
  }
  const state = kept === undefined ? 0 : kept ? 2 : 4;
  const flags = state | (confidence === undefined ? 0 : 8) | (growLine ? 16 : 0);
  return { flags, range, conf: confidence ?? "" };
}

function addUtf16Offsets(view) {
  for (const line of view.lines) {
    let scalar = 0;
    let utf16 = 0;
    function at(offset) {
      while (scalar < offset) {
        utf16 += line.text.codePointAt(utf16) > 0xffff ? 2 : 1;
        scalar += 1;
      }
      return utf16;
    }
    for (const word of line.words) {
      word.utf16Start = at(word.charStart);
      word.utf16End = at(word.charEnd);
      let sliceStart = word.utf16Start;
      for (const slice of word.slices ?? []) {
        slice.utf16Start = sliceStart;
        sliceStart += slice.text.length;
        slice.utf16End = sliceStart;
      }
    }
  }
}

export class LrsyncError extends Error {
  constructor({ code, line, column, scalar, message, dropped }, warnings = [], options) {
    super(
      `${code} at ${line}:${column}${scalar === undefined ? "" : `: ${scalar}`}${message ? `: ${message}` : ""}`,
      options,
    );
    this.name = "LrsyncError";
    this.code = code;
    this.line = line;
    this.column = column;
    if (scalar !== undefined) this.scalar = scalar;
    if (dropped !== undefined) this.dropped = dropped;
    this.warnings = warnings;
  }
}

/**
 * Load a browser URL or a Node file path or file URL.
 * Calls accept up to 1 MiB of UTF-8 DSL or 64 MiB of UTF-8 JSON. Larger input
 * throws LrsyncError with E_PAYLOAD_LIMIT at 1:1.
 */
export async function loadLrsync(source) {
  let exports;
  try {
    let bytes;
    const isNode = Boolean(globalThis.process?.versions?.node);
    if (isNode && (!(source instanceof URL) || source.protocol === "file:")) {
      const { readFile } = await import("node:fs/promises");
      bytes = await readFile(source);
    } else {
      const response = await fetch(source);
      if (!response.ok) throw new Error(`Wasm request returned ${response.status}`);
      bytes = await response.arrayBuffer();
    }
    const { instance } = await WebAssembly.instantiate(bytes, {});
    exports = instance.exports;
    if (
      !(exports.memory instanceof WebAssembly.Memory) ||
      ["lrsync_input", "lrsync_run", "lrsync_output"].some(
        (name) => typeof exports[name] !== "function",
      )
    ) {
      throw new Error("LRSync wasm exports missing");
    }
  } catch (cause) {
    throw new LrsyncError({ code: "E_WASM_LOAD", line: 1, column: 1 }, [], { cause });
  }

  const { memory, lrsync_input, lrsync_run, lrsync_output } = exports;
  const encoder = new TextEncoder();
  const decoder = new TextDecoder("utf-8", { fatal: true });

  function encodeInput(text, limit, limitCode) {
    if (typeof text !== "string") {
      throw requestError("E_WASM_INPUT");
    }
    // UTF-8 uses at least as many bytes as the string has UTF-16 code units.
    if (text.length > limit) {
      throw requestError(limitCode);
    }
    // TextEncoder would silently replace unpaired surrogates with U+FFFD.
    const surrogate = UNPAIRED_SURROGATE.exec(text);
    if (surrogate) {
      const prefix = text.slice(0, surrogate.index).split("\n");
      const column = encoder.encode(prefix.at(-1)).length + 1;
      throw new LrsyncError({ code: "E_UTF8", line: prefix.length, column });
    }
    return encoder.encode(text);
  }

  function run(operation, text, option, header = "") {
    const limit = operation === FROM_JSON ? 64 * MIB : MIB;
    const bytes = encodeInput(text, limit, "E_PAYLOAD_LIMIT");
    const prefix = typeof header === "string" ? encoder.encode(header) : header;
    const input = lrsync_input(operation, prefix.length + bytes.length);
    if (input) {
      const buffer = new Uint8Array(memory.buffer, input, prefix.length + bytes.length);
      buffer.set(prefix);
      buffer.set(bytes, prefix.length);
    }

    const length = lrsync_run(option);
    const output = new Uint8Array(memory.buffer, lrsync_output(), length);
    const result = JSON.parse(decoder.decode(output));
    if (!result.ok) throw new LrsyncError(result.error, result.warnings);
    return result;
  }

  function runValue(operation, text, option, header) {
    const { value, warnings } = run(operation, text, option, header);
    return { value, warnings };
  }

  return {
    validate(text, { strict = false } = {}) {
      return run(VALIDATE, text, strict ? 1 : 0);
    },
    canonicalize(text, { strict = false } = {}) {
      return runValue(CANONICALIZE, text, strict ? 1 : 0);
    },
    toJson(text, { strict = false } = {}) {
      return runValue(TO_JSON, text, strict ? 1 : 0);
    },
    fromJson(json, { strict = false } = {}) {
      return runValue(FROM_JSON, json, strict ? 1 : 0);
    },
    fromLyrics(text, { title } = {}) {
      if (title === undefined) return runValue(FROM_LYRICS, text, 0);
      const bytes = encodeInput(title, 16_384, "E_PHYSICAL_LINE_LIMIT");
      if (bytes.length > 16_384) throw requestError("E_PHYSICAL_LINE_LIMIT");
      return runValue(FROM_LYRICS, text, bytes.length + 1, bytes);
    },
    words(text, { strict = false } = {}) {
      const result = runValue(WORDS, text, strict ? 1 : 0);
      addUtf16Offsets(result.value);
      return result;
    },
    cadence(text, { division = 4, strict = false } = {}) {
      const option = Number.isInteger(division) && division >= 1 && division <= 255 ? division : 0;
      return runValue(CADENCE, text, option + (strict ? CADENCE_STRICT : 0));
    },
    retime(text, { pointer, start, end, kept, confidence, growLine = false, strict = false } = {}) {
      const { flags, range, conf } = prepareRetime({ pointer, start, end, kept, confidence, growLine });
      return runValue(RETIME, text, (strict ? 1 : 0) | flags, `${pointer}\n${range}\n${conf}\n`);
    },
    retimeMany(text, changes, { strict = false } = {}) {
      if (!Array.isArray(changes)) throw requestError("E_WASM_INPUT");
      let header = `${changes.length}\n`;
      for (const item of changes) {
        if (!item || typeof item !== "object") throw requestError("E_WASM_INPUT");
        const { flags, range, conf } = prepareRetime(item);
        header += `${flags}\n${item.pointer}\n${range}\n${conf}\n`;
      }
      return runValue(RETIME_MANY, text, strict ? 1 : 0, header);
    },
    edit(source, { line, text, strict = false } = {}) {
      if (typeof line !== "string" || line.includes("\n") || UNPAIRED_SURROGATE.test(line)) {
        throw requestError("E_POINTER");
      }
      if (typeof text !== "string" || UNPAIRED_SURROGATE.test(text)) {
        throw requestError("E_EDIT_TEXT");
      }
      if (line.length > EDIT_FIELD_LIMIT || text.length > EDIT_FIELD_LIMIT) {
        throw requestError("E_PAYLOAD_LIMIT");
      }
      const length = encoder.encode(text).length;
      if (length > EDIT_FIELD_LIMIT) throw requestError("E_PAYLOAD_LIMIT");
      return runValue(EDIT, source, strict ? 1 : 0, `${line}\n${length}\n${text}`);
    },
  };
}
