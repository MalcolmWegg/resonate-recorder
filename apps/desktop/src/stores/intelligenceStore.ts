import { loadSidesPrefs, saveSidesPrefs } from './sidesPrefs';
import { create } from 'zustand';
import {
  cmdExportTakeTranscriptSrt,
  cmdImportCallSheetCsv,
  cmdImportSidesDocument,
  cmdImportSidesPdfBytes,
  cmdSaveLiveTimeMachine,
  cmdSaveTimeMachineRehearsal,
} from '../ipc/commands';
import { adaptRustCallSheet, adaptRustSidesDoc } from '../ipc/intelligenceAdapters';
import { formatDurationTc, parseCallSheetFallback, parseSidesFallback, type ParsedCallSheet } from '../ipc/intelligenceParsers';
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
import { useSlateStore } from './slateStore';
import { useTakesStore } from './takesStore';
import { useTracksStore } from './tracksStore';

const initialSidesPrefs = loadSidesPrefs();

interface IntelligenceStoreState {
  sidesDrawerOpen: boolean;
  sidesZoomPct: number;
  sidesPopOut: boolean;
  rawPdfFallback: boolean;
  rawPdfUrl: string | null;
  sidesImportOpen: boolean;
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
  importSidesContent: (title: string, content: string, format?: 'text' | 'fdx') => Promise<void>;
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
  pinScriptCue: (sceneNumber, elementId, text, author = 'Mixer') => {
    const clean = text.trim();
    if (!clean) return;
    const cue: PinnedCueItem = {
      id: `cue-${Date.now()}-${Math.floor(Math.random() * 1000)}`,
      sceneNumber,
      elementId,
      text: clean,
      color: '#FFB000',
      author,
    };
    set((s) => ({ pinnedCues: [...s.pinnedCues, cue] }));
  },
  removeScriptCue: (cueId) =>
    set((s) => ({ pinnedCues: s.pinnedCues.filter((c) => c.id !== cueId) })),
  setSidesDocument: (sidesDoc) => set({ sidesDoc }),
  importSidesContent: async (title, content, format) => {
    const ipcDoc = await cmdImportSidesDocument(title, content, format).catch(() => null);
    const parsed = ipcDoc ? adaptRustSidesDoc(ipcDoc) : parseSidesFallback(title, content);
    const firstEl = parsed.scenes[0]?.elements[0]?.id ?? null;
    set({ sidesDoc: parsed, activeElementId: firstEl, sidesImportOpen: false });
  },
  importSidesPdfFile: async (file) => {
    const prevUrl = get().rawPdfUrl;
    if (prevUrl && typeof URL !== 'undefined' && typeof URL.revokeObjectURL === 'function') {
      URL.revokeObjectURL(prevUrl);
    }
    const nextUrl =
      typeof URL !== 'undefined' && typeof URL.createObjectURL === 'function'
        ? URL.createObjectURL(file)
        : null;
    const bytes = Array.from(new Uint8Array(await file.arrayBuffer()));
    let ipcDoc: Awaited<ReturnType<typeof cmdImportSidesPdfBytes>> | null = null;
    let reason = 'no scenes found';
    try {
      ipcDoc = await cmdImportSidesPdfBytes(file.name, bytes);
    } catch (err) {
      reason = String(err).replace(/^(Error: )?parser error: /, '');
    }
    if (ipcDoc && ipcDoc.scenes.length > 0) {
      const parsed = adaptRustSidesDoc(ipcDoc);
      set({
        sidesDoc: parsed,
        rawPdfUrl: nextUrl,
        rawPdfFallback: false,
        activeElementId: parsed.scenes[0]?.elements[0]?.id ?? null,
        sidesImportOpen: false,
      });
      return { ok: true, message: `Extracted ${parsed.scenes.length} scene(s) from ${file.name}.` };
    }
    // Keep the current script; the original pages stay available behind RAW PDF.
    set({ rawPdfUrl: nextUrl });
    return { ok: false, message: `Could not read ${file.name}: ${reason}.` };
  },
  importCallSheet: async (csvText, applyToTracks = true) => {
    const ipcRes = await cmdImportCallSheetCsv(csvText, 5).catch(() => null);
    const parsed: ParsedCallSheet = ipcRes ? adaptRustCallSheet(ipcRes) : parseCallSheetFallback(csvText, 5);
    set({ callSheet: parsed });
    if (applyToTracks) {
      const tracksState = useTracksStore.getState();
      for (const s of parsed.suggestions) {
        const idx = s.channel - 1;
        const current = tracksState.tracks[idx];
        // Q42 safety: only fill empty/default tracks automatically.
        if (current && (!current.name.trim() || /^Track\s+\d+$/i.test(current.name))) {
          tracksState.setTrackName(idx, s.trackName);
        }
      }
    }
    return parsed;
  },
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
  upsertWorkerTranscript: (ev) =>
    set((s) => ({
      transcripts: [
        { takeId: ev.takeId, roll: ev.roll, scene: ev.scene, take: ev.take, modelId: ev.modelId, language: 'en', segments: ev.segments },
        ...s.transcripts.filter((t) => t.takeId !== ev.takeId),
      ],
    })),
  exportTakeSrtLocal: (takeId) => {
    const tr = get().transcripts.find((t) => t.takeId === takeId);
    if (!tr) return null;
    const msg = `EXPORTED ${tr.scene}_T${String(tr.take).padStart(2, '0')}.srt (${tr.segments.length} lines)`;
    set({ lastSrtExportMessage: msg });
    void cmdExportTakeTranscriptSrt({
      takeId: tr.takeId,
      roll: tr.roll,
      scene: tr.scene,
      take: tr.take,
      segments: tr.segments.map((seg) => ({
        start_sec: seg.startSec,
        end_sec: seg.endSec,
        timecode: seg.timecode,
        text: seg.text,
        confidence: seg.confidence,
      })),
    }).catch(() => null);
    return msg;
  },
}));
