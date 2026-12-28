/**
 * Show Playback engine: decodes real cue files, measures their duration / waveform peaks /
 * tempo, and plays them through Web Audio with varispeed and A-B looping. Nothing here is
 * synthesized — a cue without decoded audio cannot play and has no waveform.
 */
import { forgetOnCart, give, placeOnCart, playOnCart, stopOnCart } from './cartSound';
import { getAudioContext } from './playbackAudioEngine';
import { songsOnCart } from '../stores/playToStore';

export const PEAK_BINS = 160;
const BPM_MIN = 60;
const BPM_MAX = 180;
/** Normalized autocorrelation needed before a tempo is reported (below: "no clear beat"). */
const MIN_TEMPO_CONFIDENCE = 0.3;
/** Mean rise in level per frame relative to mean level; a steady tone/drone sits near 0. */
const MIN_ONSET_STRENGTH = 0.02;

export interface DecodedCue {
  durationSec: number;
  peaks: number[];
  bpm: number | null;
}

const buffers = new Map<string, AudioBuffer>();
const detected = new Map<string, number | null>();

interface Voice {
  cueId: string;
  source: AudioBufferSourceNode;
  startCtxTime: number;
  startPosSec: number;
  rate: number;
  loop: { a: number; b: number } | null;
}
let voice: Voice | null = null;
/** The cue that plays on the cart's outputs. */
let onCart: string | null = null;

const nameOf = (cueId: string) => `cue-${encodeURIComponent(cueId)}`;
const handOver = (cueId: string, buf: AudioBuffer) => give(nameOf(cueId), buf, () => buf);

/** Songs go to the cart's outputs from now on: have them ready there before PLAY is pressed. */
export function handOverCues(): void {
  if (songsOnCart()) buffers.forEach((b, id) => void handOver(id, b).catch(() => undefined));
}

export function computePeaks(buf: AudioBuffer, bins = PEAK_BINS): number[] {
  const len = buf.length;
  const out = new Array<number>(bins).fill(0);
  if (len === 0) return out;
  const chans = Array.from({ length: buf.numberOfChannels }, (_, c) => buf.getChannelData(c));
  for (let b = 0; b < bins; b += 1) {
    const from = Math.floor((b * len) / bins);
    const to = Math.max(from + 1, Math.floor(((b + 1) * len) / bins));
    let peak = 0;
    for (const ch of chans) {
      for (let i = from; i < to; i += 1) {
        const v = Math.abs(ch[i]);
        if (v > peak) peak = v;
      }
    }
    out[b] = Math.min(1, peak);
  }
  return out;
}

/** Onset-envelope autocorrelation tempo estimate. Returns null when there is no clear beat. */
export function estimateTempo(mono: Float32Array, sampleRate: number): number | null {
  const hop = 512;
  const frames = Math.floor(Math.min(mono.length, sampleRate * 60) / hop);
  if (frames < 16) return null;
  const energy = new Float32Array(frames);
  for (let f = 0; f < frames; f += 1) {
    let e = 0;
    for (let i = f * hop; i < (f + 1) * hop; i += 1) e += mono[i] * mono[i];
    energy[f] = Math.sqrt(e / hop);
  }
  const onset = new Float32Array(frames);
  let mean = 0;
  let level = 0;
  for (let f = 1; f < frames; f += 1) {
    onset[f] = Math.max(0, energy[f] - energy[f - 1]);
    mean += onset[f];
    level += energy[f];
  }
  if (level < 1e-9 || mean / level < MIN_ONSET_STRENGTH) return null;
  mean /= frames;
  for (let f = 0; f < frames; f += 1) onset[f] = Math.max(0, onset[f] - mean);
  let r0 = 0;
  for (let f = 0; f < frames; f += 1) r0 += onset[f] * onset[f];
  if (r0 < 1e-9) return null;
  const fps = sampleRate / hop;
  const minLag = Math.floor((fps * 60) / BPM_MAX);
  const maxLag = Math.min(frames - 1, Math.ceil((fps * 60) / BPM_MIN));
  let bestLag = 0;
  let best = 0;
  for (let lag = minLag; lag <= maxLag; lag += 1) {
    let r = 0;
    for (let f = lag; f < frames; f += 1) r += onset[f] * onset[f - lag];
    r /= frames - lag;
    if (r > best) {
      best = r;
      bestLag = lag;
    }
  }
  const confidence = best / (r0 / frames);
  if (bestLag === 0 || confidence < MIN_TEMPO_CONFIDENCE) return null;
  return Math.round((fps * 60) / bestLag);
}

function mixToMono(buf: AudioBuffer): Float32Array {
  const out = new Float32Array(buf.length);
  for (let c = 0; c < buf.numberOfChannels; c += 1) {
    const ch = buf.getChannelData(c);
    for (let i = 0; i < buf.length; i += 1) out[i] += ch[i] / buf.numberOfChannels;
  }
  return out;
}

/** Decode a dropped/browsed file and register it under `cueId`. Throws if it can't be decoded. */
export async function loadCueFile(cueId: string, file: Blob): Promise<DecodedCue> {
  const ctx = getAudioContext();
  if (!ctx) throw new Error('Audio playback is not available in this window');
  const buf = await ctx.decodeAudioData(await file.arrayBuffer());
  buffers.set(cueId, buf);
  const bpm = estimateTempo(mixToMono(buf), buf.sampleRate);
  detected.set(cueId, bpm);
  if (songsOnCart()) void handOver(cueId, buf).catch(() => undefined);
  return { durationSec: buf.duration, peaks: computePeaks(buf), bpm };
}

/** Tempo measured from the cue's audio when it was loaded (null = no clear beat). */
export function detectedTempo(cueId: string): number | null {
  return detected.get(cueId) ?? null;
}

export function cueHasAudio(cueId: string): boolean {
  return buffers.has(cueId);
}

/** Unpacked, a song takes ten times the room of an MP3: about 23 MB a minute. */
const bytesOf = (b: AudioBuffer) => b.length * b.numberOfChannels * 4;

/**
 * Unpacked songs beyond `maxBytes` leave the memory, the one not used for the longest time first.
 * `inUse` count as used now. Only songs that `canReload` go, and never the one that plays.
 */
export function makeRoom(maxBytes: number, inUse: string[], canReload: (cueId: string) => boolean): void {
  for (const id of [...inUse].reverse()) {
    const b = buffers.get(id);
    if (!b) continue;
    buffers.delete(id);
    buffers.set(id, b);
  }
  let total = [...buffers.values()].reduce((sum, b) => sum + bytesOf(b), 0);
  for (const [id, b] of [...buffers]) {
    if (total <= maxBytes) return;
    if (inUse.includes(id) || voice?.cueId === id || onCart === id || !canReload(id)) continue;
    buffers.delete(id);
    forgetOnCart(nameOf(id));
    total -= bytesOf(b);
  }
}

export function forgetCue(cueId: string): void {
  if (voice?.cueId === cueId || onCart === cueId) stopCue();
  buffers.delete(cueId);
  forgetOnCart(nameOf(cueId));
  detected.delete(cueId);
}

export function playCue(
  cueId: string,
  fromSec: number,
  ratePct: number,
  loop: { a: number; b: number } | null,
): boolean {
  stopCue();
  const buf = buffers.get(cueId);
  if (!buf) return false;
  const rate = Math.max(0.25, Math.min(2, ratePct / 100));
  const validLoop = loop && loop.b > loop.a ? loop : null;
  if (songsOnCart()) {
    onCart = cueId;
    playOnCart(nameOf(cueId), handOver(cueId, buf), { from: fromSec, rate, loop: validLoop });
    return true;
  }
  const ctx = getAudioContext();
  if (!ctx) return false;
  const source = ctx.createBufferSource();
  source.buffer = buf;
  source.playbackRate.value = rate;
  if (validLoop) {
    source.loop = true;
    source.loopStart = validLoop.a;
    source.loopEnd = Math.min(buf.duration, validLoop.b);
  }
  source.connect(ctx.destination);
  const start = Math.max(0, Math.min(buf.duration, fromSec));
  const v: Voice = { cueId, source, startCtxTime: ctx.currentTime, startPosSec: start, rate, loop: validLoop };
  source.onended = () => {
    // Natural end: cuePositionSec() then reports null and the UI stops.
    if (voice === v) voice = null;
  };
  source.start(0, start);
  voice = v;
  return true;
}

export function stopCue(): void {
  if (onCart !== null) stopOnCart(nameOf(onCart));
  onCart = null;
  const v = voice;
  voice = null;
  if (!v) return;
  try {
    v.source.onended = null;
    v.source.stop();
  } catch {
    // already stopped
  }
}

/** Live playhead position in cue seconds, or null when nothing is playing. */
export function cuePositionSec(): number | null {
  if (onCart !== null) return placeOnCart(nameOf(onCart));
  const ctx = getAudioContext();
  if (!voice || !ctx) return null;
  const pos = voice.startPosSec + (ctx.currentTime - voice.startCtxTime) * voice.rate;
  const lp = voice.loop;
  if (lp && pos >= lp.b) {
    const span = lp.b - lp.a;
    return lp.a + ((pos - lp.a) % span);
  }
  return pos;
}
