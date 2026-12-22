import { loadSidesPrefs, saveSidesPrefs } from './sidesPrefs';
import { create } from 'zustand';
import { cmdSaveLiveTimeMachine, cmdSaveTimeMachineRehearsal } from '../ipc/commands';
import { formatDurationTc, type ParsedCallSheet } from '../ipc/intelligenceParsers';
import { SEED_PINNED_CUES, SEED_QC_MARKERS, SEED_RF_OVERLAY, SEED_SIDES_DOC, SEED_TRANSCRIPTS } from '../ipc/intelligenceSeed';
import type {
  PinnedCueItem,
  QcMarkerItem,
  RfOverlayInfo,
  SidesDocumentItem,
  TakeTranscriptItem,
  TimeMachineState,
  TranscriptHitItem,
  WorkerTranscriptEvent,
} from '../ipc/intelligenceTypes';
import { createSidesActions, type SidesFormat } from './sidesActions';
import { useSlateStore } from './slateStore';
import { useTakesStore } from './takesStore';
import { useTracksStore } from './tracksStore';

const initialSidesPrefs = loadSidesPrefs();

export interface IntelligenceStoreState {
  sidesDrawerOpen: boolean;
  sidesZoomPct: number;
  sidesPopOut: boolean;
  rawPdfFallback: boolean;
  rawPdfUrl: string | null;
  sidesImportOpen: boolean;
  /** Scene picked by hand in the drawer (cleared when the slate scene changes). */
  sidesManualScene: string | null;
  sidesDoc: SidesDocumentItem;
  callSheet: ParsedCallSheet | null;
  pinnedCues: PinnedCueItem[];
  autoFollowEnabled: boolean;
  autoFollowManualPaused: boolean;
  autoFollowDpcPaused: boolean;
  activeElementId: string | null;
  activeSpeakerTracks: number[];
  nextSpeakerTracks: number[];
  nextSpeakerLabel: string | null;
  rfByTrack: Record<number, RfOverlayInfo>;
  qcMarkers: QcMarkerItem[];
  transcripts: TakeTranscriptItem[];
  timeMachine: TimeMachineState;
  lastSrtExportMessage: string | null;
  toggleSidesDrawer: () => void;
  zoomSidesIn: () => void;
  zoomSidesOut: () => void;
  resetSidesZoom: () => void;
  toggleSidesPopOut: () => void;
  toggleRawPdfFallback: () => void;
  setSidesImportOpen: (open: boolean) => void;
  setSidesManualScene: (scene: string | null) => void;
  toggleAutoFollow: () => void;
  pauseAutoFollowFromScroll: () => void;
  resumeAutoFollow: () => void;
  setAutoFollowDpcPaused: (paused: boolean) => void;
  setActiveElement: (
    elementId: string | null,
    activeTracks: number[],
    nextTracks: number[],
    nextLabel: string | null,
  ) => void;
  pinScriptCue: (sceneNumber: string, elementId: string, text: string, author?: string) => void;
  removeScriptCue: (cueId: string) => void;
  setSidesDocument: (doc: SidesDocumentItem) => void;
  importSidesContent: (title: string, content: string, format?: SidesFormat) => Promise<void>;
  importSidesPdfFile: (file: File) => Promise<{ ok: boolean; message: string }>;
  importCallSheet: (csvText: string, applyToTracks?: boolean) => Promise<ParsedCallSheet>;
  dismissQcMarker: (id: string) => void;
  setTimeMachineWindow: (secs: 30 | 120 | 300) => void;
  saveTimeMachineRehearsal: (isRecording: boolean) => boolean;
  searchTranscripts: (query: string, activeRoll: string, allRolls: boolean) => TranscriptHitItem[];
  exportTakeSrtLocal: (takeId: string) => string | null;
  upsertWorkerTranscript: (ev: WorkerTranscriptEvent) => void;
}
export const useIntelligenceStore = create<IntelligenceStoreState>((set, get) => ({
  sidesDrawerOpen: initialSidesPrefs.sidesDrawerOpen ?? false,
  sidesZoomPct: initialSidesPrefs.sidesZoomPct ?? 100,
  sidesPopOut: false,
  rawPdfFallback: false,
  rawPdfUrl: null,
  sidesImportOpen: false,
  sidesManualScene: null,
  sidesDoc: (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) ? { title: 'No Script Loaded', revisionColor: 'White', twoUpDetected: false, watermarksStripped: 0, rawPdfAvailable: false, scenes: [] } : SEED_SIDES_DOC,
  callSheet: null,
  pinnedCues: (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) ? [] : SEED_PINNED_CUES,
  autoFollowEnabled: false,
  autoFollowManualPaused: false,
  autoFollowDpcPaused: false,
  activeElementId: (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) ? null : 'el-0002',
  activeSpeakerTracks: (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) ? [] : [4],
  nextSpeakerTracks: (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) ? [] : [5],
  nextSpeakerLabel: (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) ? null : 'NEXT: CH 06 SARAH',
  rfByTrack: (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) ? {} : SEED_RF_OVERLAY,
  qcMarkers: (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) ? [] : SEED_QC_MARKERS,
  transcripts: (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) ? [] : SEED_TRANSCRIPTS,
  timeMachine: {
    armed: true,
    capacityMins: 10,
    bufferedSecs: 412,
    captureWindowSecs: 120,
    lastSavedMessage: null,
  },
  lastSrtExportMessage: null,
  toggleSidesDrawer: () => set((s) => { const next = !s.sidesDrawerOpen; saveSidesPrefs(next, s.sidesZoomPct); return { sidesDrawerOpen: next }; }),
  zoomSidesIn: () => set((s) => { const next = Math.min(160, s.sidesZoomPct + 10); saveSidesPrefs(s.sidesDrawerOpen, next); return { sidesZoomPct: next }; }),
  zoomSidesOut: () => set((s) => { const next = Math.max(80, s.sidesZoomPct - 10); saveSidesPrefs(s.sidesDrawerOpen, next); return { sidesZoomPct: next }; }),
  resetSidesZoom: () => set((s) => { saveSidesPrefs(s.sidesDrawerOpen, 100); return { sidesZoomPct: 100 }; }),
  toggleSidesPopOut: () => set((s) => ({ sidesPopOut: !s.sidesPopOut })),
  toggleRawPdfFallback: () => set((s) => ({ rawPdfFallback: !s.rawPdfFallback })),
  setSidesImportOpen: (sidesImportOpen) => set({ sidesImportOpen }),
  toggleAutoFollow: () =>
    set((s) => ({
      autoFollowEnabled: !s.autoFollowEnabled,
      autoFollowManualPaused: false,
    })),
  pauseAutoFollowFromScroll: () =>
    set((s) => (s.autoFollowEnabled ? { autoFollowManualPaused: true } : s)),
  resumeAutoFollow: () => set({ autoFollowEnabled: true, autoFollowManualPaused: false }),
  setAutoFollowDpcPaused: (autoFollowDpcPaused) =>
    set((s) => (s.autoFollowDpcPaused === autoFollowDpcPaused ? s : { autoFollowDpcPaused })),
  setActiveElement: (activeElementId, activeSpeakerTracks, nextSpeakerTracks, nextSpeakerLabel) =>
    set({ activeElementId, activeSpeakerTracks, nextSpeakerTracks, nextSpeakerLabel }),
  dismissQcMarker: (id) =>
    set((s) => ({ qcMarkers: s.qcMarkers.filter((m) => m.id !== id) })),
  setTimeMachineWindow: (captureWindowSecs) =>
    set((s) => ({ timeMachine: { ...s.timeMachine, captureWindowSecs } })),
  saveTimeMachineRehearsal: (isRecording) => {
    if (isRecording) return false;
    const slate = useSlateStore.getState();
    const tracks = useTracksStore.getState().tracks;
    const armedTracks = tracks.filter((t) => t.armed && !t.ltcChannel);
    const win = get().timeMachine.captureWindowSecs;
    const nextTake = slate.take;
    const pad = String(nextTake).padStart(2, '0');
    const filename = `${slate.scene}_T${pad}_REHEARSAL.WAV`;
    const trackNames = armedTracks.map((t) => t.name);
    useTakesStore.getState().prependTake({
      id: `tm-${Date.now()}`,
      scene: slate.scene,
      take: nextTake,
      roll: slate.roll,
      tcStart: '01:14:00:00',
      durationSecs: win,
      durationTc: formatDurationTc(win),
      trackCount: Math.max(2, armedTracks.length),
      circled: false,
      wildTrack: true,
      falseTake: false,
      notes: `TIME-MACHINE REHEARSAL (${win}s saved)`,
      filename,
      verified: true,
      trackNames: trackNames.length >= 2 ? trackNames : ['Mix L', 'Mix R'],
    });
    slate.setTake(nextTake + 1);
    set((s) => ({
      timeMachine: {
        ...s.timeMachine,
        lastSavedMessage: `SAVED ${filename} (${win}s BWF/iXML)`,
      },
    }));
    void cmdSaveLiveTimeMachine(win)
      .then((res) => {
        if (!res) {
          void cmdSaveTimeMachineRehearsal({ projectName: slate.project, roll: slate.roll, scene: slate.scene, take: nextTake, durationSecs: win, trackNames }).catch(() => null);
        }
      })
      .catch(() => null);

    return true;
  },
  searchTranscripts: (query, activeRoll, allRolls) => {
    const needle = query.trim().toLowerCase();
    if (!needle) return [];
    const hits: TranscriptHitItem[] = [];
    for (const tr of get().transcripts) {
      if (!allRolls && tr.roll.toLowerCase() !== activeRoll.toLowerCase()) continue;
      for (const seg of tr.segments) {
        if (seg.text.toLowerCase().includes(needle)) {
          hits.push({
            takeId: tr.takeId,
            roll: tr.roll,
            scene: tr.scene,
            take: tr.take,
            timecode: seg.timecode,
            startSec: seg.startSec,
            snippet: seg.text,
          });
        }
      }
    }
    return hits;
  },
  ...createSidesActions(set, get),
}));
