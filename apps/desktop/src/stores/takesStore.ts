import { create } from 'zustand';
import { cmdPlayTake, cmdRetagTakeMetadata, cmdStopPlayback, cmdTrashTake } from '../ipc/commands';
import { refreshFromBackend, reportBackendError } from '../ipc/backendSync';
import { useLayoutStore } from './layoutStore';
import { isDemo } from '../ipc/demoMode';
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
  playbackStatus: string | null;
  setTakes: (takes: TakeEntry[]) => void;
  prependTake: (take: TakeEntry) => void;
  updateTakeField: (id: string, patch: Partial<TakeEntry>) => void;
  toggleCircle: (id: string) => void;
  deleteTake: (id: string) => void;
  setSearchQuery: (query: string) => void;
  toggleAllRollsScope: () => void;
  selectTake: (id: string | null) => void;
  startTakePlayback: (id: string, isRecording: boolean) => boolean;
  jumpToTakeAtOffset: (id: string, offsetSec: number, isRecording: boolean) => boolean;
  stopTakePlayback: () => void;
  setPlayheadSec: (sec: number) => void;
  seekTakePlayback: (sec: number) => void;
  setPlaybackSoloTrack: (trackIdx: number | null) => void;
}

const initial = createInitialSnapshot();

/** Show the recorder's answer. A refusal must be seen, and the list must show what is true. */
function answered(job: Promise<string | null>): void {
  void job
    .then((msg) => {
      if (msg) useLayoutStore.getState().setStatusMessage(msg);
    })
    .catch(async (err) => {
      reportBackendError(`TAKE NOT CHANGED: ${String(err)}`, 'TAKE_EDIT');
      await refreshFromBackend().catch(() => undefined);
    });
}

/** Counts the plays, so that a slow answer to an earlier one changes nothing. */
let latestPlay = 0;

function dispatchNativePlay(
  take: TakeEntry | undefined,
  offsetSec: number,
  soloTrack: number | null,
  onStatus: (msg: string | null) => void,
) {
  if (!take?.filePath) {
    onStatus(null);
    return;
  }
  const play = ++latestPlay;
  const current = () => play === latestPlay && useTakesStore.getState().playingTakeId === take.id;
  void cmdPlayTake(take.filePath, offsetSec, soloTrack)
    .then((res) => {
      if (!current()) return;
      // The sound starts now, not when the key was pressed: opening the output took a while.
      if (res?.playing) useTakesStore.setState({ playheadSec: offsetSec });
      onStatus(res?.playing ? res.message : null);
    })
    .catch((err) => {
      if (!current()) return;
      useTakesStore.setState({ playingTakeId: null, playheadSec: 0 });
      onStatus(`Playback error: ${String(err)}`);
    });
}

export const useTakesStore = create<TakesStoreState>((set, get) => ({
  // Desktop app: the take log comes from the recorder backend only (no demo takes).
  takes: !isDemo() ? [] : initial.takes,
  searchQuery: '',
  allRollsScope: false,
  selectedTakeId: !isDemo() ? null : (initial.takes[0]?.id ?? null),
  playingTakeId: null,
  playheadSec: 0,
  playbackSoloTrack: null,
  playbackStatus: null,
  setTakes: (takes) => set({ takes }),
  prependTake: (take) =>
    set((s) => ({
      takes: [take, ...s.takes],
      selectedTakeId: take.id,
    })),
  updateTakeField: (id, patch) => {
    set((s) => ({
      takes: s.takes.map((t) => (t.id === id ? { ...t, ...patch } : t)),
    }));
    answered(
      cmdRetagTakeMetadata({
        takeId: id,
        scene: patch.scene,
        take: patch.take,
        circled: patch.circled,
        wildTrack: patch.wildTrack,
        falseTake: patch.falseTake,
        notes: patch.notes,
      }),
    );
  },
  deleteTake: (id) => {
    set((s) => ({
      takes: s.takes.filter((t) => t.id !== id),
      selectedTakeId: s.selectedTakeId === id ? null : s.selectedTakeId,
      playingTakeId: s.playingTakeId === id ? null : s.playingTakeId,
    }));
    answered(cmdTrashTake(id));
  },
  toggleCircle: (id) => {
    const before = get().takes.find((t) => t.id === id);
    const nextCircled = !(before?.circled ?? false);
    set((s) => ({
      takes: s.takes.map((t) =>
        t.id === id ? { ...t, circled: nextCircled, falseTake: nextCircled ? false : t.falseTake } : t,
      ),
    }));
    answered(cmdRetagTakeMetadata({ takeId: id, circled: nextCircled }));
  },
  setSearchQuery: (searchQuery) => set({ searchQuery }),
  toggleAllRollsScope: () => set((s) => ({ allRollsScope: !s.allRollsScope })),
  selectTake: (selectedTakeId) => set({ selectedTakeId }),
  startTakePlayback: (id, isRecording) => {
    // Hard-yield: Take Review Player NEVER runs while recording
    if (isRecording) return false;
    const take = get().takes.find((t) => t.id === id);
    set({ playingTakeId: id, selectedTakeId: id, playheadSec: 0 });
    dispatchNativePlay(take, 0, get().playbackSoloTrack, (playbackStatus) =>
      set({ playbackStatus }),
    );
    return true;
  },
  jumpToTakeAtOffset: (id, offsetSec, isRecording) => {
    if (isRecording) return false;
    const target = get().takes.find((t) => t.id === id);
    const maxSec = target ? Math.max(0, target.durationSecs) : Math.max(0, offsetSec);
    const clamped = Math.max(0, Math.min(offsetSec, maxSec));
    set({ playingTakeId: id, selectedTakeId: id, playheadSec: clamped });
    dispatchNativePlay(target, clamped, get().playbackSoloTrack, (playbackStatus) =>
      set({ playbackStatus }),
    );
    return true;
  },
  stopTakePlayback: () => {
    set({ playingTakeId: null, playheadSec: 0, playbackStatus: null });
    void cmdStopPlayback();
  },
  setPlayheadSec: (playheadSec) => set({ playheadSec }),
  seekTakePlayback: (sec) => {
    const s = get();
    set({ playheadSec: sec });
    if (s.playingTakeId) {
      const target = s.takes.find((t) => t.id === s.playingTakeId);
      dispatchNativePlay(target, sec, s.playbackSoloTrack, (playbackStatus) =>
        set({ playbackStatus }),
      );
    }
  },
  setPlaybackSoloTrack: (playbackSoloTrack) => {
    const s = get();
    set({ playbackSoloTrack });
    if (s.playingTakeId) {
      const target = s.takes.find((t) => t.id === s.playingTakeId);
      dispatchNativePlay(target, s.playheadSec, playbackSoloTrack, (playbackStatus) =>
        set({ playbackStatus }),
      );
    }
  },
}));
