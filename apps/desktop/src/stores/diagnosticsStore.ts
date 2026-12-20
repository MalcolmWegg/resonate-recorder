import { create } from 'zustand';
import { createInitialSnapshot, generateLocalPreflight } from '../ipc/virtualSim';
import { isTauriRuntime } from '../ipc/daemonClient';
import type { DriveInfo, PreflightReport, SamplePadItem, ShowCueItem } from '../ipc/types';

interface DiagnosticsStoreState {
  drives: DriveInfo[];
  dpcPeakUs: number;
  dpcP99Us: number;
  dpcSeverity: 'GREEN' | 'AMBER' | 'RED';
  preflight: PreflightReport;
  showCues: ShowCueItem[];
  activeCueId: string;
  showPlaying: boolean;
  showPositionSec: number;
  showVarispeedPct: number;
  thumperEnabled: boolean;
  thumperHz: number;
  countInPa: boolean;
  countInEarwig: boolean;
  abLoopEnabled: boolean;
  abLoopStartSec: number;
  abLoopEndSec: number;
  tapTimestamps: number[];
  samplePads: SamplePadItem[];
  setDrives: (drives: DriveInfo[]) => void;
  safeEjectDrive: (driveId: string) => void;
  runCatchUpSync: () => void;
  setPreflight: (report: PreflightReport) => void;
  selectCue: (id: string) => void;
  toggleShowPlaying: () => void;
  panicCutShow: () => void;
  setShowPositionSec: (sec: number) => void;
  setShowVarispeedPct: (pct: number) => void;
  toggleThumper: () => void;
  setThumperHz: (hz: number) => void;
  toggleCountInPa: () => void;
  toggleCountInEarwig: () => void;
  toggleAbLoop: () => void;
  tapTempo: () => void;
  setCueBpm: (bpm: number) => void;
  addCueFromFile: (filename: string) => void;
  loadSamplePadFile: (id: number, filename: string) => void;
  triggerSamplePad: (id: number) => void;
}

const initial = createInitialSnapshot();

const DEFAULT_CUES: ShowCueItem[] = [
  {
    id: 'cue-1',
    title: '01 — MIDNIGHT BALLROOM (FULL MIX)',
    bpm: 118,
    ltcOffset: '01:00:00:00',
    durationSec: 214,
    markers: [
      { id: 'm1', label: 'INTRO', sec: 0 },
      { id: 'm2', label: 'VERSE 1', sec: 32 },
      { id: 'm3', label: 'CHORUS 1', sec: 78 },
      { id: 'm4', label: 'BRIDGE', sec: 136 },
      { id: 'm5', label: 'OUTRO', sec: 184 },
    ],
  },
  {
    id: 'cue-2',
    title: '02 — CLUB PULSE (THUMPER + EARWIG)',
    bpm: 126,
    ltcOffset: '02:00:00:00',
    durationSec: 185,
    markers: [
      { id: 'm6', label: 'COUNT-IN', sec: 0 },
      { id: 'm7', label: 'DROP A', sec: 24 },
      { id: 'm8', label: 'DIALOGUE BREAK', sec: 92 },
    ],
  },
];

const DEFAULT_PADS: SamplePadItem[] = [
  { id: 1, label: 'DOORBELL', hotkey: 'F1', color: '#FF6D00', loop: false, active: false },
  { id: 2, label: 'PHONE RING', hotkey: 'F2', color: '#00B0FF', loop: true, active: false },
  { id: 3, label: 'SIREN BG', hotkey: 'F3', color: '#FF2A2A', loop: true, active: false },
  { id: 4, label: 'KNOCK x3', hotkey: 'F4', color: '#FFB000', loop: false, active: false },
  { id: 5, label: 'ELEVATOR DING', hotkey: 'F5', color: '#00C853', loop: false, active: false },
  { id: 6, label: 'CAR HORN', hotkey: 'F6', color: '#AA00FF', loop: false, active: false },
  { id: 7, label: 'RAIN LOOP', hotkey: 'F7', color: '#00E5FF', loop: true, active: false },
  { id: 8, label: 'COUNT-IN 4x', hotkey: 'F8', color: '#F2F2F2', loop: false, active: false },
];

export const useDiagnosticsStore = create<DiagnosticsStoreState>((set) => ({
  // Desktop app: drives & DPC come from the backend only (no demo values).
  drives: isTauriRuntime() ? [] : initial.drives,
  dpcPeakUs: isTauriRuntime() ? 0 : initial.dpcPeakUs,
  dpcP99Us: isTauriRuntime() ? 0 : initial.dpcP99Us,
  dpcSeverity: isTauriRuntime() ? 'GREEN' : initial.dpcSeverity,
  preflight: generateLocalPreflight(),
  showCues: DEFAULT_CUES,
  activeCueId: DEFAULT_CUES[0].id,
  showPlaying: false,
  showPositionSec: 0,
  showVarispeedPct: 100,
  thumperEnabled: true,
  thumperHz: 50,
  countInPa: true,
  countInEarwig: true,
  abLoopEnabled: false,
  abLoopStartSec: 32,
  abLoopEndSec: 78,
  tapTimestamps: [],
  samplePads: DEFAULT_PADS,
  setDrives: (drives) => set({ drives }),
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
  selectCue: (activeCueId) => set({ activeCueId, showPositionSec: 0, showPlaying: false }),
  toggleShowPlaying: () => set((s) => ({ showPlaying: !s.showPlaying })),
  panicCutShow: () =>
    set((s) => ({
      showPlaying: false,
      samplePads: s.samplePads.map((p) => ({ ...p, active: false })),
    })),
  setShowPositionSec: (showPositionSec) => set({ showPositionSec }),
  setShowVarispeedPct: (pct) =>
    set({ showVarispeedPct: Math.max(25, Math.min(200, pct)) }),
  toggleThumper: () => set((s) => ({ thumperEnabled: !s.thumperEnabled })),
  setThumperHz: (hz) => set({ thumperHz: Math.max(30, Math.min(70, hz)) }),
  toggleCountInPa: () => set((s) => ({ countInPa: !s.countInPa })),
  toggleCountInEarwig: () => set((s) => ({ countInEarwig: !s.countInEarwig })),
  toggleAbLoop: () => set((s) => ({ abLoopEnabled: !s.abLoopEnabled })),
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
  addCueFromFile: (filename) =>
    set((s) => {
      const clean = filename.replace(/\.[^.]+$/, '').toUpperCase();
      const id = `cue-${Date.now()}`;
      const nextCue = {
        id,
        title: `${String(s.showCues.length + 1).padStart(2, '0')} — ${clean}`,
        bpm: 120,
        ltcOffset: '01:00:00:00',
        durationSec: 180,
        markers: [{ id: `m-${Date.now()}`, label: 'START', sec: 0 }],
      };
      return { showCues: [...s.showCues, nextCue], activeCueId: id };
    }),
  loadSamplePadFile: (id, filename) =>
    set((s) => ({
      samplePads: s.samplePads.map((p) =>
        p.id === id ? { ...p, label: filename.replace(/\.[^.]+$/, '').toUpperCase().slice(0, 18) } : p,
      ),
    })),
  triggerSamplePad: (id) =>
    set((s) => ({
      samplePads: s.samplePads.map((p) =>
        p.id === id ? { ...p, active: !p.active } : p,
      ),
    })),
}));
