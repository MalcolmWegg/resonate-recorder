import { create } from 'zustand';
import { isDemo } from '../ipc/demoMode';
import { createInitialSnapshot, generateLocalPreflight } from '../ipc/virtualSim';
import { forgetSamplePad, stopAllSamplePads } from '../ipc/playbackAudioEngine';
import { cueHasAudio, forgetCue, playCue, stopCue } from '../ipc/showPlayer';
import { onBeat, preRollSecs } from '../components/playback/songGrid';
import { useSongTools } from './songTools';
import type { DriveInfo, PowerInfo, PreflightReport, SamplePadItem, ShowCueItem } from '../ipc/types';

/** After a restart the songs are loaded one after the other. */
export type SongState = 'loading' | 'missing';

interface DiagnosticsStoreState {
  drives: DriveInfo[];
  power: PowerInfo | null;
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
  songStates: Record<string, SongState>;
  setDrives: (drives: DriveInfo[]) => void;
  setPower: (power: PowerInfo | null) => void;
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
  /** Change the picked song. */
  editCue: (part: Partial<Pick<ShowCueItem, 'ltcOffset' | 'beatOffsetSec' | 'fadeInSec' | 'fadeOutSec'>>) => void;
  addCue: (cue: ShowCueItem) => void;
  /** Off the list. The number in front of each title is its place there. */
  removeCue: (id: string) => void;
  /** No copy of it could be kept. */
  dropSongFile: (file: string) => void;
  loadSamplePadFile: (id: number, filename: string, file?: string) => void;
  setSamplePad: (id: number, label: string, file?: string) => void;
  clearSamplePad: (id: number) => void;
  /** `key`: the ID of a cue, the file of a pad. `null`: it can be played. */
  setSongState: (key: string, state: SongState | null) => void;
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
  color,
  loop: false,
  active: false,
}));

type Get = () => DiagnosticsStoreState;

const picked = (s: DiagnosticsStoreState) => s.showCues.find((c) => c.id === s.activeCueId);

function loopOf(s: DiagnosticsStoreState) {
  return s.abLoopEnabled ? { a: s.abLoopStartSec, b: s.abLoopEndSec } : null;
}

/** (Re)start the player at `posSec` with the current rate/loop; false if the cue has no audio. */
function restartPlayer(get: Get, posSec: number, fadeInSec = 0): boolean {
  const s = get();
  const startTc = picked(s)?.ltcOffset || '00:00:00:00';
  return playCue(s.activeCueId, posSec, s.showVarispeedPct, loopOf(s), { fadeInSec, startTc });
}

/** Started by hand: with the pre-roll and the fade of the song. */
function startPlayer(get: Get, posSec: number): boolean {
  const cue = picked(get());
  const early = cue ? preRollSecs(useSongTools.getState().preRoll, cue) : 0;
  return restartPlayer(get, posSec - early, cue?.fadeInSec ?? 0);
}

export const useDiagnosticsStore = create<DiagnosticsStoreState>((set, get) => ({
  // Desktop app: drives come from the backend only (no demo values).
  drives: !isDemo() ? [] : initial.drives,
  power: null,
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
  songStates: {},
  setDrives: (drives) => set({ drives }),
  setPower: (power) => set({ power }),
  setPreflight: (preflight) => set({ preflight }),
  selectCue: (activeCueId) => {
    stopCue();
    set({ activeCueId, showPositionSec: 0, showPlaying: false, abLoopEnabled: false, abLoopArmed: false });
  },
  toggleShowPlaying: () => {
    if (get().showPlaying) {
      stopCue(picked(get())?.fadeOutSec ?? 0);
      set({ showPlaying: false });
      return;
    }
    if (!cueHasAudio(get().activeCueId)) return;
    set({ showPlaying: startPlayer(get, get().showPositionSec) });
  },
  playShowFrom: (sec) => {
    const s = get();
    if (!cueHasAudio(s.activeCueId)) return;
    // From behind the loop the player would jump back into it.
    if (s.abLoopEnabled && sec >= s.abLoopEndSec) set({ abLoopEnabled: false });
    set({ showPositionSec: sec, showPlaying: startPlayer(get, sec) });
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
    const cue = picked(s);
    const here = Math.max(0, s.showPositionSec);
    const pos = cue && useSongTools.getState().snap ? onBeat(cue, here) : here;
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
        c.id === s.activeCueId ? { ...c, bpm: Math.max(40, Math.min(240, Number(bpm.toFixed(2)))) } : c,
      ),
    })),
  editCue: (part) =>
    set((s) => ({ showCues: s.showCues.map((c) => (c.id === s.activeCueId ? { ...c, ...part } : c)) })),
  addCue: (cue) =>
    set((s) => ({
      showCues: [...s.showCues, cue],
      activeCueId: s.activeCueId || cue.id,
    })),
  removeCue: (id) => {
    const s = get();
    const at = s.showCues.findIndex((c) => c.id === id);
    if (at < 0) return;
    forgetCue(id);
    const showCues = s.showCues
      .filter((c) => c.id !== id)
      .map((c, i) => ({ ...c, title: c.title.replace(/^\d+ — /, `${String(i + 1).padStart(2, '0')} — `) }));
    if (s.activeCueId === id || !s.activeCueId) s.selectCue(showCues[Math.min(at, showCues.length - 1)]?.id ?? '');
    set({ showCues });
  },
  dropSongFile: (file) => {
    const without = <T extends { file?: string }>(all: T[]) => all.map((x) => (x.file === file ? { ...x, file: undefined } : x));
    set((s) => ({ showCues: without(s.showCues), samplePads: without(s.samplePads) }));
  },
  loadSamplePadFile: (id, filename, file) =>
    get().setSamplePad(id, filename.replace(/\.[^.]+$/, '').toUpperCase().slice(0, 18), file),
  setSamplePad: (id, label, file) =>
    set((s) => ({ samplePads: s.samplePads.map((p) => (p.id === id ? { ...p, label, file } : p)) })),
  clearSamplePad: (id) => {
    forgetSamplePad(id);
    get().setSamplePad(id, EMPTY_PAD_LABEL);
    get().setSamplePadActive(id, false);
  },
  setSongState: (key, state) =>
    set((s) => {
      const { [key]: _, ...rest } = s.songStates;
      return { songStates: state ? { ...rest, [key]: state } : rest };
    }),
  setSamplePadActive: (id, active) =>
    set((s) => ({
      samplePads: s.samplePads.map((p) => (p.id === id ? { ...p, active } : p)),
    })),
}));
