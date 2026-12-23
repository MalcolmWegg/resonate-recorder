import { cmdSetTrackDsp, cmdSetTrackInputSource, cmdSetTrackName } from '../ipc/commands';
import { create } from 'zustand';
import { createInitialSnapshot } from '../ipc/virtualSim';
import type { DuganMode, SoloMode, TrackInfo } from '../ipc/types';
import { useOutputMatrixStore } from './outputMatrixStore';
import { useTransportStore } from './transportStore';

const ORDER_KEY = 'resonate.trackDisplayOrder.v1';
const COLOR_KEY = 'resonate.trackColors.v1';

function loadSavedOrder(count: number): number[] {
  const fallback = Array.from({ length: count }, (_, i) => i);
  if (typeof window === 'undefined' || !window.localStorage) return fallback;
  try {
    const parsed = JSON.parse(window.localStorage.getItem(ORDER_KEY) ?? 'null');
    if (Array.isArray(parsed) && parsed.length === count) return parsed as number[];
  } catch { /* ignore */ }
  return fallback;
}

function loadSavedColors(): Record<number, string> {
  if (typeof window === 'undefined' || !window.localStorage) return {};
  try {
    return JSON.parse(window.localStorage.getItem(COLOR_KEY) ?? '{}') as Record<number, string>;
  } catch { return {}; }
}

function persistOrder(order: number[]): void {
  try { window.localStorage?.setItem(ORDER_KEY, JSON.stringify(order)); } catch { /* ignore */ }
}

function persistColors(tracks: TrackInfo[]): void {
  const map: Record<number, string> = {};
  for (const t of tracks) {
    if (t.customColor) map[t.index] = t.customColor;
  }
  try { window.localStorage?.setItem(COLOR_KEY, JSON.stringify(map)); } catch { /* ignore */ }
}

export interface TrackTemplate {
  name: string;
  trackNames: string[];
}

interface TracksStoreState {
  tracks: TrackInfo[];
  displayOrder: number[];
  armedOnly: boolean;
  lastArmedIndex: number | null;
  templates: TrackTemplate[];
  setTracks: (tracks: TrackInfo[]) => void;
  toggleArmedOnly: () => void;
  toggleArm: (index: number, isRecording: boolean, shiftKey?: boolean) => boolean;
  setTrackArmed: (index: number, armed: boolean, isRecording: boolean) => void;
  setAllArmed: (armed: boolean, isRecording: boolean) => void;
  setTrackColor: (index: number, color: string | undefined) => void;
  reorderTrackDisplay: (fromTrackIndex: number, toTrackIndex: number) => void;
  resetDisplayOrder: () => void;
  toggleHideTrack: (index: number) => void;
  showAllTracks: () => void;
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
  applyTemplate: (templateName: string) => void;
  saveCurrentAsTemplate: (name: string) => void;
}

const initial = createInitialSnapshot();

export const useTracksStore = create<TracksStoreState>((set, get) => ({
  tracks: initial.tracks.map((t) => ({ ...t, customColor: loadSavedColors()[t.index] ?? t.customColor })),
  displayOrder: loadSavedOrder(initial.tracks.length),
  armedOnly: false,
  lastArmedIndex: null,
  templates: [
    {
      name: 'Standard 8ch Narrative',
      trackNames: ['MIX L', 'MIX R', 'BOOM 1', 'BOOM 2', 'LAV 1', 'LAV 2', 'LAV 3', 'LAV 4'],
    },
    {
      name: 'Cart 16ch Full ISO',
      trackNames: initial.tracks.map((t) => t.name),
    },
  ],
  setTracks: (tracks) => set((s) => {
    const colors = loadSavedColors();
    const merged = tracks.map((t) => ({ ...t, customColor: colors[t.index] ?? t.customColor }));
    const nextOrder = s.displayOrder.length === merged.length ? s.displayOrder : loadSavedOrder(merged.length);
    return { tracks: merged, displayOrder: nextOrder };
  }),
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
  toggleHideTrack: (index) =>
    set((s) => ({
      tracks: s.tracks.map((t, i) => (i === index ? { ...t, hidden: !t.hidden } : t)),
    })),
  showAllTracks: () =>
    set((s) => ({
      tracks: s.tracks.map((t) => ({ ...t, hidden: false })),
    })),
  setTrackColor: (index, customColor) =>
    set((s) => {
      const next = s.tracks.map((t, i) => (i === index ? { ...t, customColor } : t));
      persistColors(next);
      return { tracks: next };
    }),
  reorderTrackDisplay: (fromTrackIndex, toTrackIndex) =>
    set((s) => {
      if (fromTrackIndex === toTrackIndex) return s;
      const order = [...s.displayOrder];
      const fromPos = order.indexOf(fromTrackIndex);
      const toPos = order.indexOf(toTrackIndex);
      if (fromPos < 0 || toPos < 0) return s;
      const [moved] = order.splice(fromPos, 1);
      order.splice(toPos, 0, moved);
      persistOrder(order);
      return { displayOrder: order };
    }),
  resetDisplayOrder: () =>
    set((s) => {
      const order = Array.from({ length: s.tracks.length }, (_, i) => i);
      persistOrder(order);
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
  toggleStereoLink: (index) =>
    set((s) => ({
      tracks: s.tracks.map((t, i) =>
        i === index && i + 1 < s.tracks.length && !s.tracks[i + 1].ltcChannel
          ? { ...t, stereoLinkedNext: !t.stereoLinkedNext }
          : t,
      ),
    })),
  setTrackName: (index, name) => {
    set((s) => ({
      tracks: s.tracks.map((t, i) => (i === index ? { ...t, name } : t)),
    }));
    void cmdSetTrackName(index, name).catch(() => null);
  },
  setTrackGain: (index, gainDb) => {
    const clamped = Math.max(-24, Math.min(24, Math.round(gainDb)));
    set((s) => ({ tracks: s.tracks.map((t, i) => (i === index ? { ...t, gainDb: clamped } : t)) }));
    void cmdSetTrackDsp({ index, gainDb: clamped }).catch(() => null);
  },
  cycleTrackHpf: (index) => {
    let nextHpf = 80;
    set((s) => ({
      tracks: s.tracks.map((t, i) => {
        if (i !== index) return t;
        const cur = t.hpfHz ?? 0;
        nextHpf = cur === 0 ? 80 : cur === 80 ? 120 : 0;
        return { ...t, hpfHz: nextHpf };
      }),
    }));
    void cmdSetTrackDsp({ index, hpfHz: nextHpf }).catch(() => null);
  },
  toggleTrackPhase: (index) => {
    let nextInv = false;
    set((s) => ({
      tracks: s.tracks.map((t, i) => {
        if (i !== index) return t;
        nextInv = !t.phaseInvert;
        return { ...t, phaseInvert: nextInv };
      }),
    }));
    void cmdSetTrackDsp({ index, phaseInvert: nextInv }).catch(() => null);
  },
  cycleDuganMode: (index) => {
    const order: DuganMode[] = ['OFF', 'AUTO', 'MANUAL'];
    const cur = get().tracks[index]?.duganMode ?? 'OFF';
    const duganMode = order[(order.indexOf(cur) + 1) % order.length];
    set((s) => ({ tracks: s.tracks.map((t, i) => (i === index ? { ...t, duganMode } : t)) }));
    void cmdSetTrackDsp({ index, duganMode }).catch(() => null);
  },
  setDuganWeight: (index, weightDb) => {
    const duganWeightDb = Math.max(-12, Math.min(12, weightDb));
    set((s) => ({ tracks: s.tracks.map((t, i) => (i === index ? { ...t, duganWeightDb } : t)) }));
  },
  setInputSource: (trackIndex, inputSource) => {
    const before = get().tracks[trackIndex]?.inputSource;
    if (before === undefined) return;
    const show = (input: number) =>
      set((s) => ({ tracks: s.tracks.map((t, i) => (i === trackIndex ? { ...t, inputSource: input } : t)) }));
    show(inputSource);
    const { pushBanner, dismissBanner } = useTransportStore.getState();
    cmdSetTrackInputSource(trackIndex, inputSource).then(
      () => dismissBanner('PATCH'),
      (err) => {
        // Show the patch the recorder is really using, and why it did not change.
        if (get().tracks[trackIndex]?.inputSource === inputSource) show(before);
        pushBanner({ id: 'b-PATCH', severity: 'WARNING', code: 'PATCH', message: String(err) });
      },
    );
  },
  applyTemplate: (templateName) =>
    set((s) => {
      const tpl = s.templates.find((t) => t.name === templateName);
      if (!tpl) return s;
      return {
        tracks: s.tracks.map((t, i) =>
          tpl.trackNames[i] ? { ...t, name: tpl.trackNames[i] } : t,
        ),
      };
    }),
  saveCurrentAsTemplate: (name) =>
    set((s) => {
      const trimmed = name.trim();
      if (!trimmed) return s;
      const next = s.templates.filter((t) => t.name !== trimmed);
      next.push({ name: trimmed, trackNames: s.tracks.map((t) => t.name) });
      return { templates: next };
    }),
}));
