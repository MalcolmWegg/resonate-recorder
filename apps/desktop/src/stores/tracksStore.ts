import { cmdSetTrackDsp, cmdSetTrackInputSource, cmdSetTrackName } from '../ipc/commands';
import { create } from 'zustand';
import { createInitialSnapshot } from '../ipc/virtualSim';
import type { DuganMode, SoloMode, TrackInfo } from '../ipc/types';

export interface TrackTemplate {
  name: string;
  trackNames: string[];
}

interface TracksStoreState {
  tracks: TrackInfo[];
  armedOnly: boolean;
  lastArmedIndex: number | null;
  templates: TrackTemplate[];
  setTracks: (tracks: TrackInfo[]) => void;
  toggleArmedOnly: () => void;
  toggleArm: (index: number, isRecording: boolean, shiftKey?: boolean) => boolean;
  setTrackArmed: (index: number, armed: boolean, isRecording: boolean) => void;
  setAllArmed: (armed: boolean, isRecording: boolean) => void;
  setTrackColor: (index: number, color: string | undefined) => void;
  toggleHideTrack: (index: number) => void;
  showAllTracks: () => void;
  toggleSolo: (index: number, soloMode: SoloMode, additive: boolean) => void;
  clearAllSolos: () => void;
  togglePfl: (index: number) => void;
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

export const useTracksStore = create<TracksStoreState>((set) => ({
  tracks: initial.tracks,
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
  setTracks: (tracks) => set({ tracks }),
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
    set((s) => ({
      tracks: s.tracks.map((t, i) => (i === index ? { ...t, customColor } : t)),
    })),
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
  togglePfl: (index) =>
    set((s) => ({
      tracks: s.tracks.map((t, i) => (i === index ? { ...t, pfl: !t.pfl } : t)),
    })),
  toggleMute: (index) =>
    set((s) => {
      const target = s.tracks[index];
      if (!target || target.ltcChannel) return s;
      const nextMute = !target.mute;
      return {
        tracks: s.tracks.map((t, i) => {
          if (i === index) return { ...t, mute: nextMute };
          if (target.stereoLinkedNext && i === index + 1) return { ...t, mute: nextMute };
          return t;
        }),
      };
    }),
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
    set((s) => ({
      tracks: s.tracks.map((t, i) => (i === index ? { ...t, gainDb: clamped } : t)),
    }));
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
  cycleDuganMode: (index) =>
    set((s) => {
      const order: DuganMode[] = ['OFF', 'AUTO', 'MANUAL'];
      return {
        tracks: s.tracks.map((t, i) => {
          if (i !== index) return t;
          const next = order[(order.indexOf(t.duganMode) + 1) % order.length];
          return { ...t, duganMode: next };
        }),
      };
    }),
  setDuganWeight: (index, weightDb) =>
    set((s) => ({
      tracks: s.tracks.map((t, i) =>
        i === index ? { ...t, duganWeightDb: Math.max(-12, Math.min(12, weightDb)) } : t,
      ),
    })),
  setInputSource: (trackIndex, inputSource) => {
    set((s) => ({
      tracks: s.tracks.map((t, i) => (i === trackIndex ? { ...t, inputSource } : t)),
    }));
    void cmdSetTrackInputSource(trackIndex, inputSource).catch(() => null);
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
