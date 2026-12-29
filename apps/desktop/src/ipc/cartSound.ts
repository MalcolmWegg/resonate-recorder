/**
 * Songs, pads, click and thumper on the cart's own outputs. The page unpacks a sound and hands it
 * to the recorder, which adds it to what HW OUT plays.
 */
import { invoke } from '@tauri-apps/api/core';
import { useTransportStore } from '../stores/transportStore';

/** Frames in one piece. */
const PIECE = 256 * 1024;
const LOOK_MS = 500;
const BANNER = 'CART_SOUND';

function say(why: string): void {
  const banner = { id: `b-${BANNER}`, severity: 'WARNING' as const, code: BANNER };
  useTransportStore.getState().pushBanner({ ...banner, message: `NOT PLAYED ON THE CART'S OUTPUTS: ${why}` });
}

const text = (e: unknown) => (e instanceof Error ? e.message : String(e));

function toBytes(buf: AudioBuffer, channels: number, from: number): Uint8Array {
  const frames = Math.min(PIECE, buf.length - from);
  const out = new DataView(new ArrayBuffer(frames * channels * 2));
  for (let c = 0; c < channels; c += 1) {
    const data = buf.getChannelData(c);
    for (let i = 0; i < frames; i += 1) {
      const s = Math.max(-1, Math.min(1, data[from + i]));
      out.setInt16((i * channels + c) * 2, Math.round(s * 32767), true);
    }
  }
  return new Uint8Array(out.buffer);
}

async function send(name: string, buf: AudioBuffer): Promise<void> {
  const channels = Math.min(2, buf.numberOfChannels);
  for (let from = 0; from < buf.length; from += PIECE) {
    await invoke('load_sound', toBytes(buf, channels, from), {
      headers: {
        'x-name': name,
        'x-channels': String(channels),
        'x-rate': String(buf.sampleRate),
        'x-at': String(from * channels),
        'x-last': from + PIECE >= buf.length ? '1' : '0',
      },
    });
  }
}

/** What the recorder has, or is getting. `of` tells one sound from another of the same name. */
const given = new Map<string, { of: object; secs: Promise<number> }>();
let sending: Promise<unknown> = Promise.resolve();

/** Hand a sound over, once. Gives its length in seconds. */
export function give(name: string, of: object, unpack: () => Promise<AudioBuffer> | AudioBuffer): Promise<number> {
  const had = given.get(name);
  if (had?.of === of) return had.secs;
  const secs = sending.then(async () => {
    const buf = await unpack();
    await send(name, buf);
    return buf.duration;
  });
  sending = secs.catch(() => {
    if (given.get(name)?.of === of) given.delete(name);
  });
  given.set(name, { of, secs });
  return secs;
}

/** One order after the other: a STOP must not overtake its PLAY. */
let orders: Promise<unknown> = Promise.resolve();
function order(what: () => Promise<unknown> | undefined): Promise<unknown> {
  const done = orders.then(what);
  orders = done.catch(() => undefined);
  return done;
}

interface Voice {
  from: number;
  rate: number;
  loop: { a: number; b: number } | null;
  secs: number;
  /** By the clock of the page. `null` = not heard yet. */
  since: number | null;
  onEnded?: () => void;
}
const voices = new Map<string, Voice>();
let watching: number | undefined;

function over(name: string, v: Voice): void {
  if (voices.get(name) !== v) return;
  voices.delete(name);
  v.onEnded?.();
}

function placeOf(v: Voice): number {
  if (v.since === null) return v.from;
  const pos = v.from + ((performance.now() - v.since) / 1000) * v.rate;
  if (!v.loop || pos < v.loop.b) return pos;
  return v.loop.a + ((pos - v.loop.a) % (v.loop.b - v.loop.a));
}

/** Where they really are, and which have ended. */
async function look(): Promise<void> {
  const asked = performance.now();
  const there = await invoke<Array<{ name: string; posSecs: number }>>('playing_sounds').catch(() => null);
  if (!there) return;
  for (const [name, v] of [...voices]) {
    if (v.since === null || v.since > asked) continue;
    const real = there.find((p) => p.name === name);
    if (real) {
      if (Math.abs(placeOf(v) - real.posSecs) < 0.05) continue;
      v.from = real.posSecs;
      v.since = (asked + performance.now()) / 2;
      continue;
    }
    if (v.loop || placeOf(v) < v.secs - 1) say('HW OUT was switched off or opened again');
    over(name, v);
  }
}

function watch(): void {
  if (watching !== undefined) return;
  watching = window.setInterval(() => {
    if (voices.size > 0) return void look();
    window.clearInterval(watching);
    watching = undefined;
  }, LOOK_MS);
}

export interface HowToPlay {
  from?: number;
  /** 1 = as it was recorded. */
  rate?: number;
  loop?: { a: number; b: number } | null;
  onEnded?: () => void;
  fadeInSec?: number;
  /** Timecode at the start of the sound. */
  startTc?: string;
}

/** Play a sound that was, or is being, handed over. */
export function playOnCart(name: string, secs: Promise<number>, how: HowToPlay): void {
  const { from = 0, rate = 1, loop = null, onEnded, fadeInSec = 0, startTc } = how;
  const v: Voice = { from, rate, loop, secs: Infinity, since: null, onEnded };
  voices.set(name, v);
  const wanted = () => voices.get(name) === v;
  void secs
    .then((length) => {
      v.secs = length;
      if (loop) v.loop = { a: loop.a, b: Math.min(loop.b, length) };
      return order(() => {
        if (!wanted()) return undefined;
        const repeatSecs = v.loop ? [v.loop.a, v.loop.b] : null;
        return invoke('play_sound', { name, fromSecs: from, speed: rate, repeatSecs, extras: { fadeInSecs: fadeInSec, startTc } }).then(() => {
          v.since = performance.now();
          watch();
          useTransportStore.getState().dismissBanner(BANNER);
        });
      });
    })
    .catch((e) => {
      if (!wanted()) return;
      say(text(e));
      over(name, v);
    });
}

export const playsOnCart = (name: string): boolean => voices.has(name);

/** Those that still get quieter. */
const fading = new Set<string>();

export function stopOnCart(name: string, fadeSecs = 0): void {
  if (!voices.delete(name) && !(fadeSecs === 0 && fading.has(name))) return;
  if (fadeSecs > 0) fading.add(name);
  else fading.delete(name);
  void order(() => invoke('stop_sound', { name, fadeSecs })).catch(() => undefined);
}

/** `null` = it does not play. */
export function placeOnCart(name: string): number | null {
  const v = voices.get(name);
  if (!v) return null;
  const pos = placeOf(v);
  return v.loop || pos < v.secs ? pos : null;
}

/** It left the memory of the page. */
export function forgetOnCart(name: string): void {
  stopOnCart(name);
  if (!given.delete(name)) return;
  // After what is still being sent.
  sending = sending.then(() => (given.has(name) ? undefined : invoke('forget_sound', { name }))).catch(() => undefined);
}

/** The page starts afresh: what a page before it had started or loaded is not known here. */
export const startAfresh = (): Promise<unknown> => order(() => invoke('forget_all_sounds')).catch(() => undefined);

/** One beat: the thumper at `thumperHz`, or the click. */
export function beatOnCart(thumperHz: number | null, accent: boolean): void {
  void invoke('play_beat', { thumperHz, accent }).catch((e) => say(text(e)));
}
