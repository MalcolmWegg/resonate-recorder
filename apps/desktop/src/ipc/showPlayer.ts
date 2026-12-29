/**
 * Show Playback engine: decodes real cue files, measures their duration / waveform peaks /
 * tempo, and plays them through Web Audio with varispeed and A-B looping. Nothing here is
 * synthesized — a cue without decoded audio cannot play and has no waveform.
 */
import { forgetOnCart, give, placeOnCart, playOnCart, stopOnCart } from './cartSound';
import { getAudioContext } from './playbackAudioEngine';
import { songsOnCart } from '../stores/playToStore';
import { measureBeat, type Beat } from './tempo';

export const PEAK_BINS = 160;

export interface DecodedCue {
  durationSec: number;
  peaks: number[];
  bpm: number | null;
  beatOffsetSec: number;
}

const buffers = new Map<string, AudioBuffer>();
const detected = new Map<string, Beat | null>();

interface Voice {
  cueId: string;
  source: AudioBufferSourceNode;
  gain: GainNode;
  startCtxTime: number;
  startPosSec: number;
  rate: number;
  loop: { a: number; b: number } | null;
}
let voice: Voice | null = null;
/** Stopped, and still getting quieter. */
let fading: AudioBufferSourceNode | null = null;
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
  const beat = measureBeat(mixToMono(buf), buf.sampleRate);
  detected.set(cueId, beat);
  if (songsOnCart()) void handOver(cueId, buf).catch(() => undefined);
  return { durationSec: buf.duration, peaks: computePeaks(buf), bpm: beat?.bpm ?? null, beatOffsetSec: beat?.offsetSec ?? 0 };
}

/** Tempo and first beat measured from the cue's audio when it was loaded (null = no clear beat). */
export function detectedBeat(cueId: string): Beat | null {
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

export interface SongExtras {
  fadeInSec: number;
  /** Timecode at the start of the song, for the cart's outputs. */
  startTc: string;
}

/** `fromSec` below 0: so long before the song begins. */
export function playCue(
  cueId: string,
  fromSec: number,
  ratePct: number,
  loop: { a: number; b: number } | null,
  { fadeInSec, startTc }: SongExtras,
): boolean {
  stopCue();
  const buf = buffers.get(cueId);
  if (!buf) return false;
  const rate = Math.max(0.25, Math.min(2, ratePct / 100));
  const validLoop = loop && loop.b > loop.a ? loop : null;
  if (songsOnCart()) {
    onCart = cueId;
    playOnCart(nameOf(cueId), handOver(cueId, buf), { from: fromSec, rate, loop: validLoop, fadeInSec, startTc });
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
  const gain = ctx.createGain();
  source.connect(gain);
  gain.connect(ctx.destination);
  const start = Math.min(buf.duration, fromSec);
  if (fadeInSec > 0) {
    gain.gain.setValueCurveAtTime(CURVE, ctx.currentTime + Math.max(0, -start) / rate, fadeInSec);
  }
  const v: Voice = { cueId, source, gain, startCtxTime: ctx.currentTime, startPosSec: start, rate, loop: validLoop };
  source.onended = () => {
    // Natural end: cuePositionSec() then reports null and the UI stops.
    if (voice === v) voice = null;
  };
  source.start(start < 0 ? ctx.currentTime - start / rate : 0, Math.max(0, start));
  voice = v;
  return true;
}

/** Like the cart's outputs do it: even to the ear. */
const CURVE = Float32Array.from({ length: 65 }, (_, i) => (i / 64) ** 2);

/** `fadeSec`: it goes on so long, getting quieter. For the screen it has stopped. */
export function stopCue(fadeSec = 0): void {
  if (onCart !== null) stopOnCart(nameOf(onCart), fadeSec);
  onCart = null;
  const v = voice;
  voice = null;
  try {
    if (!v) {
      if (fadeSec === 0) fading?.stop();
      return;
    }
    v.source.onended = null;
    const now = v.gain.context.currentTime;
    if (fading) fading.stop();
    fading = fadeSec > 0 ? v.source : null;
    if (fadeSec > 0) {
      const level = v.gain.gain.value;
      v.gain.gain.cancelScheduledValues(now);
      v.gain.gain.setValueCurveAtTime(CURVE.map((c) => c * level).reverse(), now, fadeSec);
    }
    v.source.stop(fadeSec > 0 ? now + fadeSec : 0);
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
