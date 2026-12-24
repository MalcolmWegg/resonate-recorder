import { create } from 'zustand';
import type { TakeEntry } from '../ipc/types';

const KEY = 'resonate.takeCues.v1';
/** Cue points of the takes marked last are kept. */
const MAX_TAKES = 300;

/** Every show counts its takes from tk-0001, so the ID alone would hand one take's cue points
 *  to another. Neither part changes when a slate is corrected or a drive gets another letter. */
export const cueKey = (t: Pick<TakeEntry, 'id' | 'tcStart' | 'durationSecs'>): string =>
  `${t.id} ${t.tcStart} ${t.durationSecs.toFixed(2)}`;

/** Cue number (1-9) to seconds from the start of the take. */
export type CuePoints = Record<number, number>;

function load(): Record<string, CuePoints> {
  try {
    const saved: unknown = JSON.parse(window.localStorage.getItem(KEY) ?? '{}');
    return saved && typeof saved === 'object' && !Array.isArray(saved) ? (saved as Record<string, CuePoints>) : {};
  } catch {
    return {};
  }
}

interface TakeCuesStore {
  points: Record<string, CuePoints>;
  /** `null` takes the cue point away. */
  setPoint: (key: string, n: number, sec: number | null) => void;
}

/** Cue points 1-9 in recorded takes. They are kept on this computer, not in the audio file. */
export const useTakeCuesStore = create<TakeCuesStore>((set, get) => ({
  points: load(),
  setPoint: (key, n, sec) => {
    const { [key]: old, ...rest } = get().points;
    const mine: CuePoints = { ...old };
    if (sec === null) delete mine[n];
    else mine[n] = sec;
    const all = Object.keys(mine).length > 0 ? { ...rest, [key]: mine } : rest;
    const points = Object.fromEntries(Object.entries(all).slice(-MAX_TAKES));
    set({ points });
    try {
      window.localStorage.setItem(KEY, JSON.stringify(points));
    } catch {
      // No room: they still work until the app is closed.
    }
  },
}));
