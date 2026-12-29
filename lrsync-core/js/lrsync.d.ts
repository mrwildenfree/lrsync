export interface DroppedEditItem {
  kind: "sync" | "rel" | "stage";
  pointer: string;
}

export interface Diagnostic {
  message?: string;
  code: string;
  line: number;
  column: number;
  scalar?: string;
  dropped?: DroppedEditItem;
}

export class LrsyncError extends Error implements Diagnostic {
  readonly code: string;
  readonly line: number;
  readonly column: number;
  readonly scalar?: string;
  readonly dropped?: DroppedEditItem;
  readonly warnings: Diagnostic[];
  constructor(diagnostic: Diagnostic, warnings?: Diagnostic[], options?: { cause?: unknown });
}

export interface ValidationResult {
  ok: true;
  warnings: Diagnostic[];
}

export interface Result<T> {
  value: T;
  warnings: Diagnostic[];
}

export interface StrictOptions {
  strict?: boolean;
}

export type Layer = "lead" | "parallel";
export type LineLabel = `l${bigint}`;
export type Pointer = LineLabel | `${LineLabel}.${bigint}` | `${LineLabel}.${bigint}.${bigint}`;
export type CadenceDivision = 1 | 2 | 3 | 4 | 6 | 8 | 12;

type NonzeroDigit = "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9";
export type Confidence = "0" | "1" | `.0${NonzeroDigit}` | `.${NonzeroDigit}${"0" | NonzeroDigit}`;

export type TimingStatus =
  | { kept: true; confidence?: never }
  | { kept?: never; confidence?: Confidence };

export type BindingTiming =
  | ({ start: number; end: number; layer: Layer } & TimingStatus)
  | { start?: never; end?: never; kept?: never; confidence?: never; layer?: never };

export interface Utf16Offsets {
  /** Inclusive UTF-16 offset into the line text. Use with JavaScript string slicing. */
  utf16Start: number;
  /** Exclusive UTF-16 offset into the line text. Use with JavaScript string slicing. */
  utf16End: number;
}

export type WordSlice = { index: number; text: string } & Utf16Offsets & BindingTiming;

export interface SliceEnvelope {
  layer: Layer;
  start: number;
  end: number;
}

export type Word = {
  index: number;
  text: string;
  /** Inclusive Unicode scalar offset into the line text. Use for §10.5 coordinates. */
  charStart: number;
  /** Exclusive Unicode scalar offset into the line text. Use for §10.5 coordinates. */
  charEnd: number;
  slices?: WordSlice[];
} & Utf16Offsets & (
  | (Extract<BindingTiming, { start: number }> & { sliceEnvelopes?: never })
  | (Extract<BindingTiming, { start?: never }> & { sliceEnvelopes?: SliceEnvelope[] })
);

export type WordsLine = {
  label: LineLabel;
  section: string;
  text: string;
  /** Index into WordsView.voices for a line eligible for a role convention. */
  roleVoice?: number;
  words: Word[];
} & (
  | ({ start: number; end: number } & TimingStatus)
  | { start?: never; end?: never; kept?: never; confidence?: never }
);

export interface TempoRow {
  kind: "tempo";
  start: number;
  bpm: string;
  meter: string;
}

export type VoiceRole = "primary" | "feature" | "vocalist" | "background-vocalist";
export interface VoiceRow {
  kind: "voice";
  id: string;
  role: VoiceRole;
  name: string;
  members: string[];
  targets: string[];
  intents: string[];
}

export interface GroupReference {
  kind: "voice" | "section" | "stage";
  id: string;
}

export interface GroupOrderRow {
  kind: "group-order";
  groups: GroupReference[];
}

export interface CallResponseRow {
  kind: "rel";
  relation: "call-response";
  id: string;
  /** Call first, followed by its responses in authored order. */
  targets: [string, string, ...string[]];
}

export type CoverageRange = [start: number, end: number];
export interface VoiceCoverage {
  id: string;
  /** Half-open indices counting unsliced words and declared slices in body order. */
  text: CoverageRange[];
  /** Half-open body line indices for line-grain coverage. */
  lines: CoverageRange[];
}

export interface GroupStyle extends GroupReference, VoiceCoverage {
  intents: string[];
  wholeLines: CoverageRange[];
}

export interface WordsView {
  /** Positive decimal header version with no leading zeros. */
  version: `${bigint}`;
  meta: { key: string; value: string }[];
  tempo: TempoRow[];
  sections: string[];
  voices?: VoiceRow[];
  groupOrder?: GroupOrderRow;
  callResponses?: CallResponseRow[];
  fallbackVoice?: string;
  voiceCredits?: VoiceCoverage[];
  styleGroups?: GroupStyle[];
  lineJustify?: { token: string; lines: CoverageRange[] }[];
  localIntents?: { target: string; tokens: string[] }[];
  lines: WordsLine[];
}

export interface CadenceRow {
  pointer: `${LineLabel}.${bigint}` | `${LineLabel}.${bigint}.${bigint}`;
  layer: Layer;
  bar: number;
  step: number;
  offset: number;
}

export type CadenceResult =
  | { hasTempoMap: false; rows: [] }
  | { hasTempoMap: true; rows: CadenceRow[] };

export type RetimeChange = {
  pointer: Pointer;
  /** Integer milliseconds, 0 through 999,999,999. */
  start: number;
  /** Integer milliseconds, 0 through 999,999,999. */
  end: number;
  growLine?: boolean;
} & (
  | { kept?: true; confidence?: never }
  | { kept: false; confidence?: Confidence }
);

export type RetimeOptions = StrictOptions & RetimeChange;

export interface EditOptions extends StrictOptions {
  line: LineLabel;
  /** Decoded lyric text for the whole line. */
  text: string;
}

export interface Lrsync {
  /** All methods throw LrsyncError on invalid input or on warnings in strict mode. */
  validate(text: string, options?: StrictOptions): ValidationResult;
  canonicalize(text: string, options?: StrictOptions): Result<string>;
  /** Returns the exact JSON projection for use with fromJson. */
  toJson(text: string, options?: StrictOptions): Result<string>;
  fromJson(json: string, options?: StrictOptions): Result<string>;
  fromLyrics(text: string, options?: { title?: string }): Result<string>;
  words(text: string, options?: StrictOptions): Result<WordsView>;
  cadence(text: string, options?: StrictOptions & { division?: CadenceDivision }): Result<CadenceResult>;
  retime(text: string, options: RetimeOptions): Result<string>;
  retimeMany(text: string, changes: readonly RetimeChange[], options?: StrictOptions): Result<string>;
  edit(source: string, options: EditOptions): Result<string>;
}

export function loadLrsync(source: string | URL): Promise<Lrsync>;
