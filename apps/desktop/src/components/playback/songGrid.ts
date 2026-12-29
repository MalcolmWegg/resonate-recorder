/** Beats, bars and timecode of a song: sums only. */
import type { ShowCueItem } from '../../ipc/types';

type Beats = Pick<ShowCueItem, 'bpm' | 'beatOffsetSec'>;

export const BEATS_PER_BAR = 4;

/** Seconds from beat to beat. `null` = no tempo. */
export const beatSecs = (c: Beats): number | null => (c.bpm ? 60 / c.bpm : null);

/** Which beat `sec` is at. 0 = beat 1 of bar 1; it may lie before that. */
export const beatAt = (c: Beats, sec: number): number | null =>
  c.bpm ? ((sec - (c.beatOffsetSec ?? 0)) * c.bpm) / 60 : null;

export const isBeatOne = (beat: number): boolean => ((beat % BEATS_PER_BAR) + BEATS_PER_BAR) % BEATS_PER_BAR === 0;

/** The beat next to `sec`. Without a tempo, `sec` itself. */
export function onBeat(c: Beats, sec: number): number {
  const beat = beatAt(c, sec);
  const every = beatSecs(c);
  if (beat === null || every === null) return sec;
  let at = (c.beatOffsetSec ?? 0) + Math.round(beat) * every;
  // There is no place before the song.
  while (at < -1e-9) at += every;
  return Math.max(0, at);
}

export const PRE_ROLLS = ['off', '2s', '4s', '1bar', '2bars'] as const;
export type PreRoll = (typeof PRE_ROLLS)[number];

/** Bars need a tempo: without one, two seconds stand for a bar. */
export function preRollSecs(kind: PreRoll, c: Beats): number {
  const bar = (beatSecs(c) ?? 0.5) * BEATS_PER_BAR;
  return { off: 0, '2s': 2, '4s': 4, '1bar': bar, '2bars': 2 * bar }[kind];
}

const FPS: Record<string, [number, number]> = {
  '23.976': [24000 / 1001, 24],
  '24': [24, 24],
  '25': [25, 25],
  '29.97 DF': [30000 / 1001, 30],
  '29.97 NDF': [30000 / 1001, 30],
  '30': [30, 30],
};
const DF_10_MIN = 17982;
const DF_MIN = 1798;

function toFrames(tc: string, whole: number, drop: boolean): number {
  const [h, m, s, f] = tc.split(/[:;]/).map(Number);
  const minutes = h * 60 + m;
  const all = (minutes * 60 + s) * whole + f;
  return drop ? all - 2 * (minutes - Math.floor(minutes / 10)) : all;
}

/** Timecode `sec` after `start`. `null` = `start` is none. */
export function songTc(start: string, sec: number, fps: string): string | null {
  if (!/^\d\d:\d\d:\d\d[:;]\d\d$/.test(start)) return null;
  const [exact, whole] = FPS[fps] ?? FPS['23.976'];
  const drop = fps === '29.97 DF';
  const day = drop ? 144 * DF_10_MIN : 86_400 * whole;
  let n = toFrames(start, whole, drop) + Math.floor(sec * exact + 1e-6);
  n = ((n % day) + day) % day;
  if (drop) {
    const rest = n % DF_10_MIN;
    n += 18 * Math.floor(n / DF_10_MIN) + (rest < 2 ? 0 : 2 * Math.floor((rest - 2) / DF_MIN));
  }
  const two = (v: number) => String(Math.floor(v)).padStart(2, '0');
  const secs = Math.floor(n / whole);
  return `${two(secs / 3600)}:${two((secs / 60) % 60)}:${two(secs % 60)}${drop ? ';' : ':'}${two(n % whole)}`;
}
