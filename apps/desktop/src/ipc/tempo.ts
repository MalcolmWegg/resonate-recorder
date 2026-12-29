/** Tempo and the first beat of a song, measured from its sound. */

const BPM_MIN = 60;
const BPM_MAX = 180;
const HOP = 512;
/** Only the first part of a song is measured. */
const MAX_SECS = 60;
/** Normalized autocorrelation needed before a tempo is reported (below: "no clear beat"). */
const MIN_TEMPO_CONFIDENCE = 0.3;
/** Mean rise in level per frame relative to mean level; a steady tone/drone sits near 0. */
const MIN_ONSET_STRENGTH = 0.02;
/** Most music is made at a whole number of beats a minute. */
const NEAR_WHOLE = 0.06;

export interface Beat {
  bpm: number;
  /** The strongest beat among the first four: probably beat 1 of a bar. */
  offsetSec: number;
}

/** How much louder each frame is than the one before, around the mean. */
function rises(mono: Float32Array, sampleRate: number): Float32Array | null {
  const frames = Math.floor(Math.min(mono.length, sampleRate * MAX_SECS) / HOP);
  if (frames < 16) return null;
  const onset = new Float32Array(frames);
  let before = 0;
  let mean = 0;
  let level = 0;
  for (let f = 0; f < frames; f += 1) {
    let e = 0;
    for (let i = f * HOP; i < (f + 1) * HOP; i += 1) e += mono[i] * mono[i];
    const now = Math.sqrt(e / HOP);
    if (f > 0) {
      onset[f] = Math.max(0, now - before);
      level += now;
    }
    mean += onset[f];
    before = now;
  }
  if (level < 1e-9 || mean / level < MIN_ONSET_STRENGTH) return null;
  mean /= frames;
  for (let f = 0; f < frames; f += 1) onset[f] = Math.max(0, onset[f] - mean);
  return onset;
}

/** How alike it is to itself `lag` frames later. */
function alike(onset: Float32Array, lag: number): number {
  let r = 0;
  for (let f = lag; f < onset.length; f += 1) r += onset[f] * onset[f - lag];
  return r / (onset.length - lag);
}

/** The best whole lag in a range, and the top of the curve between its neighbours. */
function peak(onset: Float32Array, from: number, to: number): { lag: number; top: number; r: number } {
  let lag = from;
  let r = 0;
  for (let l = from; l <= to; l += 1) {
    const here = alike(onset, l);
    if (here > r) [lag, r] = [l, here];
  }
  const [a, b] = [alike(onset, lag - 1), alike(onset, lag + 1)];
  const bend = a - 2 * r + b;
  return { lag, r, top: bend < 0 ? lag + Math.max(-0.5, Math.min(0.5, (a - b) / (2 * bend))) : lag };
}

export function measureBeat(mono: Float32Array, sampleRate: number): Beat | null {
  const onset = rises(mono, sampleRate);
  if (!onset) return null;
  const frames = onset.length;
  const r0 = alike(onset, 0);
  if (r0 * frames < 1e-9) return null;
  const perMin = (sampleRate / HOP) * 60;
  const first = peak(onset, Math.floor(perMin / BPM_MAX), Math.min(frames - 2, Math.ceil(perMin / BPM_MIN)));
  if (first.r / r0 < MIN_TEMPO_CONFIDENCE) return null;
  // Over many beats the same small error is a much smaller one for each of them.
  let lag = first.top;
  for (let beats = 2; beats * lag < frames / 2; beats *= 2) {
    const mid = Math.round(beats * lag);
    const far = peak(onset, mid - 2, mid + 2);
    if (far.r / r0 < MIN_TEMPO_CONFIDENCE / 2) break;
    lag = far.top / beats;
  }
  let bpm = perMin / lag;
  bpm = Math.abs(bpm - Math.round(bpm)) < NEAR_WHOLE ? Math.round(bpm) : Number(bpm.toFixed(2));
  return { bpm, offsetSec: firstBeat(onset, perMin / bpm, sampleRate) };
}

function firstBeat(onset: Float32Array, every: number, sampleRate: number): number {
  /** All that rises at `from` and every `step` after it. */
  const sum = (from: number, step: number) => {
    let all = 0;
    let n = 0;
    for (let at = from; Math.round(at) < onset.length; at += step, n += 1) all += onset[Math.round(at)];
    return all / Math.max(1, n);
  };
  const best = (count: number, value: (n: number) => number) => {
    let found = 0;
    for (let n = 1; n < count; n += 1) if (value(n) > value(found) * 1.001) found = n;
    return found;
  };
  const beat = best(Math.floor(every), (n) => sum(n, every));
  const bar = best(4, (n) => sum(beat + n * every, 4 * every));
  return Number((((beat + bar * every) * HOP) / sampleRate).toFixed(3));
}
