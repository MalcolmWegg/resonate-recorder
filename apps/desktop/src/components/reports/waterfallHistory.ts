import { FLOOR_DB } from './spectrumRenderer';

/** How much time the waterfall shows from top to bottom. */
export const WATERFALL_SPANS = [
  { secs: 5, label: '5S' },
  { secs: 15, label: '15S' },
  { secs: 30, label: '30S' },
  { secs: 60, label: '1M' },
  { secs: 300, label: '5M' },
  { secs: 600, label: '10M' },
] as const;

export const DEFAULT_SPAN_SECS = 15;
const SPAN_KEY = 'rr.waterfallSpanSecs';

export function loadSpan(): number {
  try {
    const saved = Number(window.localStorage?.getItem(SPAN_KEY));
    return WATERFALL_SPANS.some((s) => s.secs === saved) ? saved : DEFAULT_SPAN_SECS;
  } catch {
    return DEFAULT_SPAN_SECS;
  }
}

export function saveSpan(secs: number): void {
  try {
    window.localStorage?.setItem(SPAN_KEY, String(secs));
  } catch {
    // A setting that cannot be kept still works until the app closes.
  }
}

/** At most this many samples a second, whatever the refresh rate of the screen. */
const MAX_RATE = 60;
const MIN_STEP_MS = 1000 / MAX_RATE - 2;
/** A line without a sample of its own repeats the last one, but never over a longer break. */
const MAX_HOLD_MS = 250;

/** The last ten minutes of the spectrum, so that every time setting can be drawn at once. */
export class WaterfallHistory {
  private times: Float64Array;
  private levels: Uint8Array;
  private count = 0;
  private next = 0;

  constructor(
    readonly bins: number,
    private readonly capacity = 600 * MAX_RATE,
  ) {
    this.times = new Float64Array(capacity);
    this.levels = new Uint8Array(capacity * bins);
  }

  push(timeMs: number, db: Float32Array): void {
    if (this.count > 0 && timeMs - this.timeAt(this.count - 1) < MIN_STEP_MS) return;
    const base = this.next * this.bins;
    for (let i = 0; i < this.bins; i += 1) {
      const norm = (db[i] - FLOOR_DB) / -FLOOR_DB;
      this.levels[base + i] = Math.round(Math.max(0, Math.min(1, norm)) * 255);
    }
    this.times[this.next] = timeMs;
    this.next = (this.next + 1) % this.capacity;
    this.count = Math.min(this.capacity, this.count + 1);
  }

  /** The loudest level of every bin in [fromMs, toMs), 0..255. `false` = nothing was heard then. */
  loudest(fromMs: number, toMs: number, out: Uint8Array): boolean {
    let i = this.firstAt(fromMs);
    if (i >= this.count || this.timeAt(i) >= toMs) {
      if (i === 0 || fromMs - this.timeAt(i - 1) > MAX_HOLD_MS) return false;
      out.set(this.row(i - 1));
      return true;
    }
    out.set(this.row(i));
    for (i += 1; i < this.count && this.timeAt(i) < toMs; i += 1) {
      const row = this.row(i);
      for (let b = 0; b < this.bins; b += 1) if (row[b] > out[b]) out[b] = row[b];
    }
    return true;
  }

  private slot(i: number): number {
    return (this.next - this.count + i + this.capacity) % this.capacity;
  }

  private timeAt(i: number): number {
    return this.times[this.slot(i)];
  }

  private row(i: number): Uint8Array {
    const base = this.slot(i) * this.bins;
    return this.levels.subarray(base, base + this.bins);
  }

  /** The first sample at or after this time. */
  private firstAt(timeMs: number): number {
    let lo = 0;
    let hi = this.count;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (this.timeAt(mid) < timeMs) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  }
}
