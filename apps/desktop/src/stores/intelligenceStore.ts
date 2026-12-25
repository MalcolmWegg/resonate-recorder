import { loadSidesPrefs, saveSidesPrefs } from './sidesPrefs';
import { create } from 'zustand';
import { reportBackendError } from '../ipc/backendSync';
import { cmdRescueMissedTake } from '../ipc/commands';
import { formatDurationTc, type ParsedCallSheet } from '../ipc/intelligenceParsers';
import { isDemo } from '../ipc/demoMode';
import { SEED_PINNED_CUES, SEED_QC_MARKERS, SEED_SIDES_DOC, SEED_TRANSCRIPTS } from '../ipc/intelligenceSeed';
import type {
  PinnedCueItem,
  QcMarkerItem,
  SidesDocumentItem,
  TakeTranscriptItem,
  TimeMachineState,
  TimeMachineWindow,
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
  /** The original PDF pages are shown instead of the extracted text. */
  showPdf: boolean;
  sidesPdf: Uint8Array | null;
  /** A call sheet that came as a PDF of its own. */
  callSheetPdf: Uint8Array | null;
  callSheetName: string;
  /** The call sheet lies over the script (each window for itself). */
  callSheetOpen: boolean;
  sidesImportOpen: boolean;
  /** Scene picked by hand in the drawer (cleared when the slate scene changes). */
  sidesManualScene: string | null;
  /** Scene the actors were heard in, when it is not the slate's (cleared like the one above). */
  sidesHeardScene: string | null;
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
  qcMarkers: QcMarkerItem[];
  transcripts: TakeTranscriptItem[];
  timeMachine: TimeMachineState;
  lastSrtExportMessage: string | null;
  toggleSidesDrawer: () => void;
  zoomSidesIn: () => void;
  zoomSidesOut: () => void;
  resetSidesZoom: () => void;
  toggleSidesPopOut: () => void;
  toggleShowPdf: () => void;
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
  importCallSheetPdfFile: (file: File) => Promise<{ ok: boolean; message: string }>;
  removeCallSheetPdf: () => void;
  setCallSheetOpen: (open: boolean) => void;
  importCallSheet: (csvText: string, applyToTracks?: boolean) => Promise<ParsedCallSheet>;
  dismissQcMarker: (id: string) => void;
  setTimeMachineWindow: (secs: TimeMachineWindow) => void;
  saveTimeMachineRehearsal: (isRecording: boolean) => boolean;
  searchTranscripts: (query: string, activeRoll: string, allRolls: boolean) => TranscriptHitItem[];
  exportTakeSrtLocal: (takeId: string) => string | null;
  upsertWorkerTranscript: (ev: WorkerTranscriptEvent) => void;
}
export const useIntelligenceStore = create<IntelligenceStoreState>((set, get) => ({
  sidesDrawerOpen: initialSidesPrefs.sidesDrawerOpen ?? false,
  sidesZoomPct: initialSidesPrefs.sidesZoomPct ?? 100,
  sidesPopOut: false,
  showPdf: false,
  sidesPdf: null,
  callSheetPdf: null,
  callSheetName: '',
  callSheetOpen: false,
  sidesImportOpen: false,
  sidesManualScene: null,
  sidesHeardScene: null,
  sidesDoc: !isDemo() ? { title: 'No Script Loaded', revisionColor: 'White', twoUpDetected: false, watermarksStripped: 0, rawPdfAvailable: false, scenes: [] } : SEED_SIDES_DOC,
  callSheet: null,
  pinnedCues: !isDemo() ? [] : SEED_PINNED_CUES,
  autoFollowEnabled: false,
  autoFollowManualPaused: false,
  autoFollowDpcPaused: false,
  activeElementId: !isDemo() ? null : 'el-0002',
  activeSpeakerTracks: !isDemo() ? [] : [4],
  nextSpeakerTracks: !isDemo() ? [] : [5],
  nextSpeakerLabel: !isDemo() ? null : 'NEXT: CH 06 SARAH',
  qcMarkers: !isDemo() ? [] : SEED_QC_MARKERS,
  transcripts: !isDemo() ? [] : SEED_TRANSCRIPTS,
  timeMachine: {
    armed: true,
    capacityMins: 10,
    bufferedSecs: 412,
    captureWindowSecs: 60,
    lastSavedMessage: null,
  },
  lastSrtExportMessage: null,
  toggleSidesDrawer: () => set((s) => { const next = !s.sidesDrawerOpen; saveSidesPrefs(next, s.sidesZoomPct); return { sidesDrawerOpen: next }; }),
  zoomSidesIn: () => set((s) => { const next = Math.min(160, s.sidesZoomPct + 10); saveSidesPrefs(s.sidesDrawerOpen, next); return { sidesZoomPct: next }; }),
  zoomSidesOut: () => set((s) => { const next = Math.max(80, s.sidesZoomPct - 10); saveSidesPrefs(s.sidesDrawerOpen, next); return { sidesZoomPct: next }; }),
  resetSidesZoom: () => set((s) => { saveSidesPrefs(s.sidesDrawerOpen, 100); return { sidesZoomPct: 100 }; }),
  toggleSidesPopOut: () => set((s) => ({ sidesPopOut: !s.sidesPopOut })),
  toggleShowPdf: () => set((s) => ({ showPdf: !s.showPdf })),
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
    if (!isDemo()) {
      // Show only what was written: the recorder logs the take and moves the number on.
      const say = (lastSavedMessage: string) =>
        set((s) => ({ timeMachine: { ...s.timeMachine, lastSavedMessage } }));
      say('SAVING…');
      const wanted = get().timeMachine.captureWindowSecs;
      const long = (secs: number) =>
        secs < wanted - 2 ? `ONLY ${Math.round(secs)}s WERE THERE` : `${Math.round(secs)}s`;
      void cmdRescueMissedTake(wanted)
        .then((t) => say(t ? `SAVED ${t.filename} (${long(t.durationSecs)})` : 'NOT SAVED'))
        .catch((err) => {
          say('NOT SAVED');
          reportBackendError(`TIME-MACHINE NOT SAVED: ${String(err)}`, 'TIME_MACHINE');
        });
      return true;
    }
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
