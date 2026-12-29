import { create } from 'zustand';
import { PRE_ROLLS, type PreRoll } from '../components/playback/songGrid';
import { remember, remembered } from './remember';

const KEY = 'resonate.songTools.v1';

interface SongToolsStore {
  /** How long before the place asked for a song begins. */
  preRoll: PreRoll;
  /** Clicks on the wave, cue points and the A-B loop go to the next beat. */
  snap: boolean;
  setPreRoll: (preRoll: PreRoll) => void;
  toggleSnap: () => void;
}

const saved = remembered<Partial<Pick<SongToolsStore, 'preRoll' | 'snap'>>>(KEY, {});

export const useSongTools = create<SongToolsStore>((set, get) => {
  const save = () => remember(KEY, { preRoll: get().preRoll, snap: get().snap });
  return {
    preRoll: PRE_ROLLS.find((p) => p === saved?.preRoll) ?? 'off',
    snap: saved?.snap === true,
    setPreRoll: (preRoll) => {
      set({ preRoll });
      save();
    },
    toggleSnap: () => {
      set((s) => ({ snap: !s.snap }));
      save();
    },
  };
});
