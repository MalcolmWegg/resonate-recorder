import { cmdSetTrackDsp, cmdSetTrackInputSource, cmdSetTrackName } from '../ipc/commands';
import { create } from 'zustand';
import { createInitialSnapshot } from '../ipc/virtualSim';
import type { DuganMode, SoloMode, TrackInfo } from '../ipc/types';
import { useOutputMatrixStore } from './outputMatrixStore';
import { loadTemplates, persistTemplates, type TrackTemplate } from './trackTemplates';
import { savedOrder, saveOrder, saveView, withView } from './trackView';
import { useTransportStore } from './transportStore';

interface TracksStoreState {
  tracks: TrackInfo[];
  displayOrder: number[];
  armedOnly: boolean;
  lastArmedIndex: number | null;
  templates: TrackTemplate[];
  toggleArmedOnly: () => void;
  toggleArm: (index: number, isRecording: boolean, shiftKey?: boolean) => boolean;
  setTrackArmed: (index: number, armed: boolean, isRecording: boolean) => void;
  setAllArmed: (armed: boolean, isRecording: boolean) => void;
  setTrackColor: (index: number, color: string | undefined) => void;
  reorderTrackDisplay: (fromTrackIndex: number, toTrackIndex: number) => void;
  resetDisplayOrder: () => void;
  toggleHideTrack: (index: number) => void;
  showAllTracks: () => void;
  togglePin: (index: number) => void;
  /** Which tracks are seen and where. `null` = not known, stays as it is. */
  setTrackView: (view: { order: number[] | null; hidden: number[]; pinned: number[] }) => void;
  toggleSolo: (index: number, soloMode: SoloMode, additive: boolean) => void;
  clearAllSolos: () => void;
  togglePfl: (index: number, soloMode: SoloMode, additive: boolean) => void;
  toggleMute: (index: number) => void;
  toggleStereoLink: (index: number) => void;
  setTrackName: (index: number, name: string) => void;
  setTrackGain: (index: number, gainDb: number) => void;
  cycleTrackHpf: (index: number) => void;
  toggleTrackPhase: (index: number) => void;
  cycleDuganMode: (index: number) => void;
  setDuganWeight: (index: number, weightDb: number) => void;
  setInputSource: (trackIndex: number, inputSource: number) => void;
  /** The recorder has more tracks than are shown, or fewer. */
  keepTracks: (all: TrackInfo[]) => void;
  applyTemplate: (templateName: string) => void;
  saveCurrentAsTemplate: (name: string) => void;
}

const initial = createInitialSnapshot();

export const useTracksStore = create<TracksStoreState>((set, get) => {
  /**
   * Change one track here and in the recorder. If the recorder refuses, show what it really
   * uses, and why it did not change.
   */
  const change = (index: number, patch: Partial<TrackInfo>, code: string, call: () => Promise<unknown>) => {
    const before = get().tracks[index];
    if (!before) return;
    const keys = Object.keys(patch) as (keyof TrackInfo)[];
    const show = (next: Partial<TrackInfo>) =>
      set((s) => ({ tracks: s.tracks.map((t, i) => (i === index ? { ...t, ...next } : t)) }));
    show(patch);
    const { pushBanner, dismissBanner } = useTransportStore.getState();
    call().then(
      () => dismissBanner(code),
      (err) => {
        const now = get().tracks[index];
        const undo = keys.filter((k) => now?.[k] === patch[k]).map((k) => [k, before[k]]);
        show(Object.fromEntries(undo));
        pushBanner({ id: `b-${code}`, severity: 'WARNING', code, message: String(err) });
      },
    );
  };
  const listen = (index: number, patch: Omit<Parameters<typeof cmdSetTrackDsp>[0], 'index'>) =>
    change(index, patch, 'TRACK', () => cmdSetTrackDsp({ index, ...patch }));
  return {
    tracks: withView(initial.tracks),
    displayOrder: savedOrder(initial.tracks.length),
    armedOnly: false,
    lastArmedIndex: null,
    templates: loadTemplates(initial.tracks.map((t) => t.name)),
    keepTracks: (all) => {
      const have = get().tracks;
      if (all.length === 0 || all.length === have.length) return;
      set({
        tracks: [...have.slice(0, all.length), ...withView(all.slice(have.length))],
        displayOrder: savedOrder(all.length),
        lastArmedIndex: null,
      });
    },
    toggleArmedOnly: () => set((s) => ({ armedOnly: !s.armedOnly })),
    toggleArm: (index, isRecording, shiftKey = false) => {
      if (isRecording) return false;
      let changed = false;
      set((s) => {
        const target = s.tracks[index];
        if (!target || target.ltcChannel) return s;
        changed = true;
        const nextArmed = !target.armed;
        const lo = shiftKey && s.lastArmedIndex !== null ? Math.min(s.lastArmedIndex, index) : index;
        const hi = shiftKey && s.lastArmedIndex !== null ? Math.max(s.lastArmedIndex, index) : index;
        const next = s.tracks.map((t, i) => {
          if (t.ltcChannel) return t;
          if (shiftKey && s.lastArmedIndex !== null && i >= lo && i <= hi) {
            return { ...t, armed: nextArmed };
          }
          if (i === index) return { ...t, armed: nextArmed };
          if (target.stereoLinkedNext && i === index + 1) {
            return { ...t, armed: nextArmed };
          }
          return t;
        });
        return { tracks: next, lastArmedIndex: index };
      });
      return changed;
    },
    setTrackArmed: (index, armed, isRecording) => {
      if (isRecording) return;
      set((s) => {
        const target = s.tracks[index];
        if (!target || target.ltcChannel) return s;
        return {
          tracks: s.tracks.map((t, i) => {
            if (t.ltcChannel) return t;
            if (i === index) return { ...t, armed };
            if (target.stereoLinkedNext && i === index + 1) return { ...t, armed };
            return t;
          }),
          lastArmedIndex: index,
        };
      });
    },
    setAllArmed: (armed, isRecording) => {
      if (isRecording) return;
      set((s) => ({
        tracks: s.tracks.map((t) => (t.ltcChannel ? t : { ...t, armed })),
      }));
    },
    toggleHideTrack: (index) => {
      set((s) => ({
        tracks: s.tracks.map((t, i) => (i === index ? { ...t, hidden: !t.hidden } : t)),
      }));
      saveView(get().tracks);
    },
    showAllTracks: () => {
      set((s) => ({ tracks: s.tracks.map((t) => ({ ...t, hidden: false })) }));
      saveView(get().tracks);
    },
    togglePin: (index) => {
      set((s) => ({ tracks: s.tracks.map((t, i) => (i === index ? { ...t, pinned: !t.pinned } : t)) }));
      saveView(get().tracks);
    },
    setTrackView: ({ order, hidden, pinned }) => {
      set((s) => ({
        displayOrder: order ?? s.displayOrder,
        tracks: s.tracks.map((t) => ({ ...t, hidden: hidden.includes(t.index), pinned: pinned.includes(t.index) })),
      }));
      saveOrder(get().displayOrder);
      saveView(get().tracks);
    },
    setTrackColor: (index, customColor) => {
      set((s) => ({ tracks: s.tracks.map((t, i) => (i === index ? { ...t, customColor } : t)) }));
      saveView(get().tracks);
    },
    reorderTrackDisplay: (fromTrackIndex, toTrackIndex) =>
      set((s) => {
        if (fromTrackIndex === toTrackIndex) return s;
        const order = [...s.displayOrder];
        const fromPos = order.indexOf(fromTrackIndex);
        const toPos = order.indexOf(toTrackIndex);
        if (fromPos < 0 || toPos < 0) return s;
        const [moved] = order.splice(fromPos, 1);
        order.splice(toPos, 0, moved);
        saveOrder(order);
        return { displayOrder: order };
      }),
    resetDisplayOrder: () =>
      set((s) => {
        const order = Array.from({ length: s.tracks.length }, (_, i) => i);
        saveOrder(order);
        return { displayOrder: order };
      }),
    toggleSolo: (index, soloMode, additive) =>
      set((s) => {
        const target = s.tracks[index];
        if (!target) return s;
        const nextSolo = !target.solo;
        const exclusive = soloMode === 'EXCLUSIVE' && !additive;
        const next = s.tracks.map((t, i) => {
          if (i === index) return { ...t, solo: nextSolo };
          if (target.stereoLinkedNext && i === index + 1) return { ...t, solo: nextSolo };
          return exclusive ? { ...t, solo: false } : t;
        });
        return { tracks: next };
      }),
    clearAllSolos: () =>
      set((s) => ({
        tracks: s.tracks.map((t) => ({ ...t, solo: false, pfl: false })),
      })),
    togglePfl: (index, soloMode, additive) =>
      set((s) => {
        const exclusive = soloMode === 'EXCLUSIVE' && !additive;
        return { tracks: s.tracks.map((t, i) => (i === index ? { ...t, pfl: !t.pfl } : exclusive ? { ...t, pfl: false } : t)) };
      }),
    toggleMute: (index) => {
      const { tracks } = get();
      const target = tracks[index];
      if (!target || target.ltcChannel) return;
      const mute = !target.mute;
      const hit = (i: number) => i === index || (target.stereoLinkedNext && i === index + 1);
      set({ tracks: tracks.map((t, i) => (hit(i) ? { ...t, mute } : t)) });
      tracks.forEach((_, i) => {
        if (hit(i)) void useOutputMatrixStore.getState().patchTrackSend({ index: i, mute });
      });
    },
    toggleStereoLink: (index) => {
      const [t, next] = get().tracks.slice(index, index + 2);
      if (!t || !next || t.ltcChannel || next.ltcChannel) return;
      listen(index, { stereoLinkedNext: !t.stereoLinkedNext });
    },
    setTrackName: (index, name) => change(index, { name }, 'TRACK', () => cmdSetTrackName(index, name)),
    setTrackGain: (index, gainDb) =>
      listen(index, { gainDb: Math.max(-24, Math.min(24, Math.round(gainDb))) }),
    cycleTrackHpf: (index) => {
      const cur = get().tracks[index]?.hpfHz ?? 0;
      listen(index, { hpfHz: cur === 0 ? 80 : cur === 80 ? 120 : 0 });
    },
    toggleTrackPhase: (index) => listen(index, { phaseInvert: !get().tracks[index]?.phaseInvert }),
    cycleDuganMode: (index) => {
      const order: DuganMode[] = ['OFF', 'AUTO', 'MANUAL'];
      const cur = get().tracks[index]?.duganMode ?? 'OFF';
      listen(index, { duganMode: order[(order.indexOf(cur) + 1) % order.length] });
    },
    setDuganWeight: (index, weightDb) =>
      listen(index, { duganWeightDb: Math.max(-12, Math.min(12, weightDb)) }),
    setInputSource: (trackIndex, inputSource) =>
      change(trackIndex, { inputSource }, 'PATCH', () => cmdSetTrackInputSource(trackIndex, inputSource)),
    applyTemplate: (templateName) => {
      const { templates, tracks, setTrackName } = get();
      const names = templates.find((t) => t.name === templateName)?.trackNames ?? [];
      // One by one through the same door as typing a name: the recorder writes these into the files.
      tracks.forEach((t, i) => {
        if (names[i] && names[i] !== t.name && !t.ltcChannel) setTrackName(i, names[i]);
      });
    },
    saveCurrentAsTemplate: (name) =>
      set((s) => {
        const trimmed = name.trim();
        if (!trimmed) return s;
        const next = s.templates.filter((t) => t.name !== trimmed);
        next.push({ name: trimmed, trackNames: s.tracks.map((t) => t.name) });
        persistTemplates(next);
        return { templates: next };
      }),
  };
});
