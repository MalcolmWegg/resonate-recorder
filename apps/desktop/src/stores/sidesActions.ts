import type { StoreApi } from 'zustand';
import { cmdExportTakeTranscriptSrt, cmdImportCallSheetCsv, cmdImportSidesDocument, cmdImportSidesPdfBytes } from '../ipc/commands';
import { anchorFor, remapCues } from '../ipc/cueAnchors';
import { adaptRustCallSheet, adaptRustSidesDoc } from '../ipc/intelligenceAdapters';
import { parseCallSheetFallback, parseSidesFallback, type ParsedCallSheet } from '../ipc/intelligenceParsers';
import type { PinnedCueItem, SidesDocumentItem } from '../ipc/intelligenceTypes';
import { saveCallSheetPdf, saveSidesPdf } from '../ipc/sidesSession';
import { linkAll, linkTranscript } from '../ipc/takeLinks';
import type { IntelligenceStoreState } from './intelligenceStore';
import { useTracksStore } from './tracksStore';

/** Whether the pages of a PDF can be shown. */
async function opensAsPdf(bytes: Uint8Array): Promise<boolean> {
  try {
    const { openPdf } = await import('../ipc/pdfDocument');
    const pdf = await openPdf(bytes);
    const ok = pdf.numPages > 0;
    void pdf.loadingTask.destroy();
    return ok;
  } catch {
    return false;
  }
}

type Set = StoreApi<IntelligenceStoreState>['setState'];
type Get = StoreApi<IntelligenceStoreState>['getState'];
export type SidesFormat = 'text' | 'fdx' | 'fountain';

/** Sides actions: imports (keeping cues on their lines and take links), cues, transcripts, SRT. */
export function createSidesActions(set: Set, get: Get) {
  const loadDoc = (parsed: SidesDocumentItem, extra: Partial<IntelligenceStoreState> = {}) => {
    const s = get();
    set({
      sidesDoc: linkAll(parsed, s.transcripts),
      pinnedCues: remapCues(s.pinnedCues, parsed),
      // No line is lit before one is spoken.
      activeElementId: null,
      sidesImportOpen: false,
      sidesManualScene: null,
      sidesHeardScene: null,
      ...extra,
    });
  };
  const loadCallSheet = (raw: Uint8Array, name: string) => {
    set({ callSheetPdf: raw, callSheetName: name, callSheetOpen: true, sidesImportOpen: false });
    saveCallSheetPdf(raw);
    return { ok: true, message: `${name} is under CALL SHEET. The sides stay as they are.` };
  };
  return {
    setCallSheetOpen: (callSheetOpen: boolean) => set({ callSheetOpen }),
    removeCallSheetPdf: () => {
      set({ callSheetPdf: null, callSheetName: '' });
      saveCallSheetPdf(null);
    },
    importCallSheetPdfFile: async (file: File) => {
      const raw = new Uint8Array(await file.arrayBuffer());
      if (!(await opensAsPdf(raw))) return { ok: false, message: `Could not read ${file.name}.` };
      return loadCallSheet(raw, file.name);
    },
    setSidesManualScene: (sidesManualScene: string | null) => set({ sidesManualScene, sidesHeardScene: null }),
    pinScriptCue: (sceneNumber: string, elementId: string, text: string, author = 'Mixer') => {
      const clean = text.trim();
      if (!clean) return;
      const el = get()
        .sidesDoc.scenes.find((s) => s.sceneNumber === sceneNumber)
        ?.elements.find((e) => e.id === elementId);
      const cue: PinnedCueItem = {
        id: `cue-${Date.now()}-${Math.floor(Math.random() * 1000)}`,
        sceneNumber,
        elementId,
        text: clean,
        color: '#FFB000',
        author,
        anchorText: el ? anchorFor(el) : undefined,
      };
      set((s) => ({ pinnedCues: [...s.pinnedCues, cue] }));
    },
    removeScriptCue: (cueId: string) => set((s) => ({ pinnedCues: s.pinnedCues.filter((c) => c.id !== cueId) })),
    setSidesDocument: (sidesDoc: SidesDocumentItem) => set({ sidesDoc }),
    importSidesContent: async (title: string, content: string, format?: SidesFormat) => {
      // Null only without the recorder behind the page. A refusal goes to the operator, and the
      // script that is loaded stays.
      const ipcDoc = await cmdImportSidesDocument(title, content, format).catch((err) => {
        throw new Error(`Could not read ${title}: ${String(err).replace(/^(Error: )?parser error: /, '')}`);
      });
      const parsed = ipcDoc ? adaptRustSidesDoc(ipcDoc) : parseSidesFallback(title, content);
      if (!parsed.scenes.length) throw new Error(`Could not read ${title}: no scenes found`);
      loadDoc(parsed, { showPdf: false, sidesPdf: null });
      saveSidesPdf(null);
    },
    importSidesPdfFile: async (file: File) => {
      const raw = new Uint8Array(await file.arrayBuffer());
      let ipcDoc: Awaited<ReturnType<typeof cmdImportSidesPdfBytes>> | null = null;
      let reason = 'no scenes found';
      try {
        ipcDoc = await cmdImportSidesPdfBytes(file.name, Array.from(raw));
      } catch (err) {
        reason = String(err).replace(/^(Error: )?parser error: /, '');
      }
      if (ipcDoc && ipcDoc.scenes.length > 0) {
        const parsed = adaptRustSidesDoc(ipcDoc);
        loadDoc(parsed, { sidesPdf: raw, showPdf: true, callSheetOpen: false });
        saveSidesPdf(raw);
        return { ok: true, message: `Extracted ${parsed.scenes.length} scene(s) from ${file.name}.` };
      }
      if (!(await opensAsPdf(raw))) return { ok: false, message: `Could not read ${file.name}: ${reason}.` };
      // It has text but no script: a call sheet that came on its own. The sides stay loaded.
      if (/no screenplay pages/i.test(reason)) return loadCallSheet(raw, file.name);
      // A scan: no lines to follow, but the pages are there to read.
      loadDoc({ title: file.name, revisionColor: 'White', twoUpDetected: false, watermarksStripped: 0, rawPdfAvailable: true, scenes: [] }, { sidesPdf: raw, showPdf: true, sidesImportOpen: true });
      saveSidesPdf(raw);
      return { ok: true, message: `${file.name} is shown as it is, without auto-follow: ${reason}.` };
    },
    importCallSheet: async (csvText: string, applyToTracks = true) => {
      const ipcRes = await cmdImportCallSheetCsv(csvText, 5).catch(() => null);
      const parsed: ParsedCallSheet = ipcRes ? adaptRustCallSheet(ipcRes) : parseCallSheetFallback(csvText, 5);
      set({ callSheet: parsed });
      if (applyToTracks) {
        const tracksState = useTracksStore.getState();
        for (const s of parsed.suggestions) {
          const current = tracksState.tracks[s.channel - 1];
          // Q42 safety: only fill empty/default tracks automatically.
          if (current && (!current.name.trim() || /^Track\s+\d+$/i.test(current.name))) {
            tracksState.setTrackName(s.channel - 1, s.trackName);
          }
        }
      }
      return parsed;
    },
    upsertWorkerTranscript: (ev: Parameters<IntelligenceStoreState['upsertWorkerTranscript']>[0]) =>
      set((s) => {
        const tr = { takeId: ev.takeId, roll: ev.roll, scene: ev.scene, take: ev.take, modelId: ev.modelId, language: 'en', segments: ev.segments };
        return { transcripts: [tr, ...s.transcripts.filter((t) => t.takeId !== ev.takeId)], sidesDoc: linkTranscript(s.sidesDoc, tr) };
      }),
    exportTakeSrtLocal: (takeId: string) => {
      const tr = get().transcripts.find((t) => t.takeId === takeId);
      if (!tr) return null;
      const name = `${tr.scene}_T${String(tr.take).padStart(2, '0')}.srt`;
      set({ lastSrtExportMessage: `EXPORTING ${name}...` });
      const segments = tr.segments.map((seg) => ({ start_sec: seg.startSec, end_sec: seg.endSec, timecode: seg.timecode, text: seg.text, confidence: seg.confidence }));
      void cmdExportTakeTranscriptSrt({ takeId: tr.takeId, roll: tr.roll, scene: tr.scene, take: tr.take, segments })
        .then((res) => set({ lastSrtExportMessage: `EXPORTED ${name} (${tr.segments.length} lines) ${res ? ` → ${res.srtPath}` : ''}` }))
        .catch((err) => set({ lastSrtExportMessage: `SRT EXPORT FAILED: ${String(err)}` }));
      return name;
    },
  };
}
