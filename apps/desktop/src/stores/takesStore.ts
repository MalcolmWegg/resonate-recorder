import { create } from 'zustand';
import { createInitialSnapshot } from '../ipc/virtualSim';
import type { TakeEntry } from '../ipc/types';

interface TakesStoreState {
  takes: TakeEntry[];
  searchQuery: string;
  allRollsScope: boolean;
  selectedTakeId: string | null;
  playingTakeId: string | null;
  playheadSec: number;
  playbackSoloTrack: number | null;
  setTakes: (takes: TakeEntry[]) => void;
  prependTake: (take: TakeEntry) => void;
  updateTakeField: (id: string, patch: Partial<TakeEntry>) => void;
  toggleCircle: (id: string) => void;
  setSearchQuery: (query: string) => void;
  toggleAllRollsScope: () => void;
  selectTake: (id: string | null) => void;
  startTakePlayback: (id: string, isRecording: boolean) => boolean;
  jumpToTakeAtOffset: (id: string, offsetSec: number, isRecording: boolean) => boolean;
  stopTakePlayback: () => void;
  setPlayheadSec: (sec: number) => void;
  setPlaybackSoloTrack: (trackIdx: number | null) => void;
}

const initial = createInitialSnapshot();

export const useTakesStore = create<TakesStoreState>((set) => ({
  takes: initial.takes,
  searchQuery: '',
  allRollsScope: false,
  selectedTakeId: initial.takes[0]?.id ?? null,
  playingTakeId: null,
  playheadSec: 0,
  playbackSoloTrack: null,
  setTakes: (takes) => set({ takes }),
  prependTake: (take) =>
    set((s) => ({
      takes: [take, ...s.takes],
      selectedTakeId: take.id,
    })),
  updateTakeField: (id, patch) =>
    set((s) => ({
      takes: s.takes.map((t) => (t.id === id ? { ...t, ...patch } : t)),
    })),
  toggleCircle: (id) =>
    set((s) => ({
      takes: s.takes.map((t) =>
        t.id === id ? { ...t, circled: !t.circled, falseTake: !t.circled ? false : t.falseTake } : t,
      ),
    })),
  setSearchQuery: (searchQuery) => set({ searchQuery }),
  toggleAllRollsScope: () => set((s) => ({ allRollsScope: !s.allRollsScope })),
  selectTake: (selectedTakeId) => set({ selectedTakeId }),
  startTakePlayback: (id, isRecording) => {
    // Hard-yield: Take Review Player NEVER runs while recording
    if (isRecording) return false;
    set({ playingTakeId: id, selectedTakeId: id, playheadSec: 0 });
    return true;
  },
  jumpToTakeAtOffset: (id, offsetSec, isRecording) => {
    if (isRecording) return false;
    set((s) => {
      const target = s.takes.find((t) => t.id === id);
      const maxSec = target ? Math.max(0, target.durationSecs) : Math.max(0, offsetSec);
      const clamped = Math.max(0, Math.min(offsetSec, maxSec));
      return { playingTakeId: id, selectedTakeId: id, playheadSec: clamped };
    });
    return true;
  },
  stopTakePlayback: () => set({ playingTakeId: null, playheadSec: 0 }),
  setPlayheadSec: (playheadSec) => set({ playheadSec }),
  setPlaybackSoloTrack: (playbackSoloTrack) => set({ playbackSoloTrack }),
}));
