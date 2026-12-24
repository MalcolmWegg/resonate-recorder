import { create } from 'zustand';
import type { ShowCueItem, TakeEntry } from '../ipc/types';

/** Cue points of the takes and songs marked last are kept. */
const MAX_KEPT = 300;

/** Every show counts its takes from tk-0001, so the ID alone would hand one take's cue points
 *  to another. Neither part changes when a slate is corrected or a drive gets another letter. */
export const cueKey = (t: Pick<TakeEntry, 'id' | 'tcStart' | 'durationSecs'>): string =>
  `${t.id} ${t.tcStart} ${t.durationSecs.toFixed(2)}`;

/** Its file and length: the number in front of the title is only its place in the list. */
export const songKey = (c: Pick<ShowCueItem, 'title' | 'durationSec'>): string =>
  `${c.title.replace(/^\d+ — /, '')} ${c.durationSec.toFixed(2)}`;

/** Cue number (1-9) to seconds from the start of the take or song. */
export type CuePoints = Record<number, number>;

function load(storageKey: string): Record<string, CuePoints> {
  try {
    const saved: unknown = JSON.parse(window.localStorage.getItem(storageKey) ?? '{}');
    return saved && typeof saved === 'object' && !Array.isArray(saved) ? (saved as Record<string, CuePoints>) : {};
  } catch {
    return {};
  }
}

interface CuePointsStore {
  points: Record<string, CuePoints>;
  /** `null` takes the cue point away. */
  setPoint: (key: string, n: number, sec: number | null) => void;
}

/** They are kept on this computer, not in the audio file. */
const cuePointsStore = (storageKey: string) => create<CuePointsStore>((set, get) => ({
  points: load(storageKey),
  setPoint: (key, n, sec) => {
    const { [key]: old, ...rest } = get().points;
    const mine: CuePoints = { ...old };
    if (sec === null) delete mine[n];
    else mine[n] = sec;
    const all = Object.keys(mine).length > 0 ? { ...rest, [key]: mine } : rest;
    const points = Object.fromEntries(Object.entries(all).slice(-MAX_KEPT));
    set({ points });
    try {
      window.localStorage.setItem(storageKey, JSON.stringify(points));
    } catch {
      // No room: they still work until the app is closed.
    }
  },
}));

/** Cue points 1-9 in recorded takes. */
export const useTakeCuesStore = cuePointsStore('resonate.takeCues.v1');
/** Cue points 1-9 in the songs of SHOW CUES. */
export const useSongCuesStore = cuePointsStore('resonate.songCues.v1');
