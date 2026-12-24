import { create } from 'zustand';
import { isDemo } from '../ipc/demoMode';
import { createInitialSnapshot, generateLocalPreflight } from '../ipc/virtualSim';
import { stopAllSamplePads } from '../ipc/playbackAudioEngine';
import { cueHasAudio, playCue, stopCue } from '../ipc/showPlayer';
import type { DpcSeverity } from '../ipc/meterTypes';
import type { DriveInfo, PowerInfo, PreflightReport, SamplePadItem, ShowCueItem } from '../ipc/types';

interface DiagnosticsStoreState {
  drives: DriveInfo[];
  power: PowerInfo | null;
  dpcPeakUs: number;
  dpcP99Us: number;
  dpcSeverity: DpcSeverity;
  preflight: PreflightReport;
  showCues: ShowCueItem[];
  activeCueId: string;
  showPlaying: boolean;
  /** Lit for a moment on every beat of the cue that plays (`useShowBeat`). */
  beatLamp: boolean;
  showPositionSec: number;
  showVarispeedPct: number;
  thumperEnabled: boolean;
  thumperHz: number;
  countInPa: boolean;
  countInEarwig: boolean;
  abLoopEnabled: boolean;
  /** A point set, waiting for B. */
  abLoopArmed: boolean;
  abLoopStartSec: number;
  abLoopEndSec: number;
  tapTimestamps: number[];
  samplePads: SamplePadItem[];
  setDrives: (drives: DriveInfo[]) => void;
  setPower: (power: PowerInfo | null) => void;
  safeEjectDrive: (driveId: string) => void;
  runCatchUpSync: () => void;
  setPreflight: (report: PreflightReport) => void;
  selectCue: (id: string) => void;
  toggleShowPlaying: () => void;
  /** Play the chosen cue from `sec`, playing or not. */
  playShowFrom: (sec: number) => void;
  /** Player reached the end of the cue. */
  showEnded: () => void;
  panicCutShow: () => void;
  /** Playhead update from the live player (no re-seek). */
  setShowPositionSec: (sec: number) => void;
  /** User seek: moves the playhead and re-starts playback there if rolling. */
  seekShow: (sec: number) => void;
  setShowVarispeedPct: (pct: number) => void;
  toggleThumper: () => void;
  setThumperHz: (hz: number) => void;
  toggleCountInPa: () => void;
  toggleCountInEarwig: () => void;
  /** SET A → SET B (loop on) → clear. */
  stepAbLoop: () => void;
  tapTempo: () => void;
  setCueBpm: (bpm: number) => void;
  addCue: (cue: ShowCueItem) => void;
  loadSamplePadFile: (id: number, filename: string) => void;
  setSamplePadActive: (id: number, active: boolean) => void;
}

const initial = createInitialSnapshot();

/** Desktop: nothing is reported until the audit has actually run on this machine. */
const NOT_RUN_PREFLIGHT: PreflightReport = { overall: 'Unknown', items: [] };

const PAD_COLORS = ['#FF6D00', '#00B0FF', '#FF2A2A', '#FFB000', '#00C853', '#AA00FF', '#00E5FF', '#F2F2F2'];
export const EMPTY_PAD_LABEL = 'EMPTY — DROP FILE';

const EMPTY_PADS: SamplePadItem[] = PAD_COLORS.map((color, i) => ({
  id: i + 1,
  label: EMPTY_PAD_LABEL,
  hotkey: `F${i + 1}`,
  color,
  loop: false,
  active: false,
}));

type Get = () => DiagnosticsStoreState;

function loopOf(s: DiagnosticsStoreState) {
  return s.abLoopEnabled ? { a: s.abLoopStartSec, b: s.abLoopEndSec } : null;
}

/** (Re)start the player at `posSec` with the current rate/loop; false if the cue has no audio. */
function restartPlayer(get: Get, posSec: number): boolean {
  const s = get();
  return playCue(s.activeCueId, posSec, s.showVarispeedPct, loopOf(s));
}

export const useDiagnosticsStore = create<DiagnosticsStoreState>((set, get) => ({
  // Desktop app: drives & DPC come from the backend only (no demo values).
  drives: !isDemo() ? [] : initial.drives,
  power: null,
  dpcPeakUs: !isDemo() ? 0 : initial.dpcPeakUs,
  dpcP99Us: !isDemo() ? 0 : initial.dpcP99Us,
  dpcSeverity: !isDemo() ? 'NONE' : initial.dpcSeverity,
  preflight: !isDemo() ? NOT_RUN_PREFLIGHT : generateLocalPreflight(),
  showCues: [],
  activeCueId: '',
  showPlaying: false,
  beatLamp: false,
  showPositionSec: 0,
  showVarispeedPct: 100,
  // Off until somebody wants them: they sound on the same output as the cue.
  thumperEnabled: false,
  thumperHz: 50,
  countInPa: false,
  countInEarwig: false,
  abLoopEnabled: false,
  abLoopArmed: false,
  abLoopStartSec: 0,
  abLoopEndSec: 0,
  tapTimestamps: [],
  samplePads: EMPTY_PADS,
  setDrives: (drives) => set({ drives }),
  setPower: (power) => set({ power }),
  safeEjectDrive: (driveId) =>
    set((s) => ({
      drives: s.drives.map((d) =>
        d.id === driveId ? { ...d, status: 'EJECTED', queuePct: 0 } : d,
      ),
    })),
  runCatchUpSync: () =>
    set((s) => ({
      drives: s.drives.map((d) => ({ ...d, status: 'OK', queuePct: 0 })),
    })),
  setPreflight: (preflight) => set({ preflight }),
  selectCue: (activeCueId) => {
    stopCue();
    set({ activeCueId, showPositionSec: 0, showPlaying: false, abLoopEnabled: false, abLoopArmed: false });
  },
  toggleShowPlaying: () => {
    if (get().showPlaying) {
      stopCue();
      set({ showPlaying: false });
      return;
    }
    if (!cueHasAudio(get().activeCueId)) return;
    set({ showPlaying: restartPlayer(get, get().showPositionSec) });
  },
  playShowFrom: (sec) => {
    const s = get();
    if (!cueHasAudio(s.activeCueId)) return;
    // From behind the loop the player would jump back into it.
    if (s.abLoopEnabled && sec >= s.abLoopEndSec) set({ abLoopEnabled: false });
    set({ showPositionSec: sec, showPlaying: restartPlayer(get, sec) });
  },
  showEnded: () => set({ showPlaying: false, showPositionSec: 0 }),
  panicCutShow: () => {
    stopCue();
    stopAllSamplePads();
    set((s) => ({
      showPlaying: false,
      samplePads: s.samplePads.map((p) => ({ ...p, active: false })),
    }));
  },
  setShowPositionSec: (showPositionSec) => set({ showPositionSec }),
  seekShow: (sec) => {
    const cue = get().showCues.find((c) => c.id === get().activeCueId);
    const pos = Math.max(0, Math.min(cue?.durationSec ?? 0, sec));
    set({ showPositionSec: pos });
    if (get().showPlaying) set({ showPlaying: restartPlayer(get, pos) });
  },
  setShowVarispeedPct: (pct) => {
    set({ showVarispeedPct: Math.max(25, Math.min(200, pct)) });
    if (get().showPlaying) set({ showPlaying: restartPlayer(get, get().showPositionSec) });
  },
  toggleThumper: () => set((s) => ({ thumperEnabled: !s.thumperEnabled })),
  setThumperHz: (hz) => set({ thumperHz: Math.max(30, Math.min(70, hz)) }),
  toggleCountInPa: () => set((s) => ({ countInPa: !s.countInPa })),
  toggleCountInEarwig: () => set((s) => ({ countInEarwig: !s.countInEarwig })),
  stepAbLoop: () => {
    const s = get();
    const pos = s.showPositionSec;
    if (s.abLoopEnabled) {
      set({ abLoopEnabled: false, abLoopArmed: false });
    } else if (!s.abLoopArmed || pos <= s.abLoopStartSec) {
      set({ abLoopArmed: true, abLoopStartSec: pos });
      return;
    } else {
      set({ abLoopEnabled: true, abLoopArmed: false, abLoopEndSec: pos });
    }
    if (get().showPlaying) set({ showPlaying: restartPlayer(get, get().showPositionSec) });
  },
  tapTempo: () =>
    set((s) => {
      const now = Date.now();
      const recent = [...s.tapTimestamps.filter((t) => now - t < 3000), now].slice(-5);
      if (recent.length < 2) return { tapTimestamps: recent };
      const avgMs = (recent[recent.length - 1] - recent[0]) / (recent.length - 1);
      const bpm = Math.max(40, Math.min(240, Math.round(60000 / avgMs)));
      return {
        tapTimestamps: recent,
        showCues: s.showCues.map((c) => (c.id === s.activeCueId ? { ...c, bpm } : c)),
      };
    }),
  setCueBpm: (bpm) =>
    set((s) => ({
      showCues: s.showCues.map((c) =>
        c.id === s.activeCueId ? { ...c, bpm: Math.max(40, Math.min(240, Math.round(bpm))) } : c,
      ),
    })),
  addCue: (cue) =>
    set((s) => ({
      showCues: [...s.showCues, cue],
      activeCueId: s.activeCueId || cue.id,
    })),
  loadSamplePadFile: (id, filename) =>
    set((s) => ({
      samplePads: s.samplePads.map((p) =>
        p.id === id ? { ...p, label: filename.replace(/\.[^.]+$/, '').toUpperCase().slice(0, 18) } : p,
      ),
    })),
  setSamplePadActive: (id, active) =>
    set((s) => ({
      samplePads: s.samplePads.map((p) => (p.id === id ? { ...p, active } : p)),
    })),
}));
