import { invoke } from '@tauri-apps/api/core';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { reportBackendError } from './backendSync';
import { isTauriRuntime } from './daemonClient';
import type { PinnedCueItem, SidesDocumentItem, TakeTranscriptItem } from './intelligenceTypes';
import { linkAll } from './takeLinks';

/** This window's name in session/mirror events. */
export const WINDOW_ORIGIN =
  typeof window !== 'undefined' && window.location.search.includes('popout=sides') ? 'popout' : 'main';

/** What is on the screen is not on the drive: it would be gone after a restart. */
const notSaved = (what: string) => (err: unknown) =>
  reportBackendError(`${what} NOT SAVED, it will be gone after a restart: ${String(err)}`, 'SIDES');

interface SavedSession {
  doc: SidesDocumentItem;
  cues: PinnedCueItem[];
  callSheetName?: string;
}

/** Keep the original PDF in the project folder (empty bytes remove it). */
export function saveSidesPdf(bytes: Uint8Array | null): void {
  if (!isTauriRuntime()) return;
  void invoke('save_sides_pdf', { bytes: Array.from(bytes ?? []) }).catch(notSaved('SCRIPT PDF'));
}

/** The same for a call sheet that came on its own. */
export function saveCallSheetPdf(bytes: Uint8Array | null): void {
  if (!isTauriRuntime()) return;
  void invoke('save_sides_pdf', { bytes: Array.from(bytes ?? []), callSheet: true }).catch(notSaved('CALL SHEET'));
}

async function savedPdf(callSheet = false): Promise<Uint8Array | null> {
  const buf = await invoke<ArrayBuffer | number[]>('load_sides_pdf', { callSheet }).catch(() => null);
  // Nothing saved can arrive as an empty list, which has no `byteLength`.
  const bytes = new Uint8Array(buf ?? []);
  return bytes.length > 0 ? bytes : null;
}

/** Load the saved script, cues, original PDF and take transcripts (main window, at start). */
export async function restoreSidesSession(): Promise<void> {
  if (!isTauriRuntime()) return;
  const [saved, transcripts, pdf, callSheetPdf] = await Promise.all([
    invoke<SavedSession | null>('load_sides_session').catch(() => null),
    invoke<TakeTranscriptItem[]>('load_take_transcripts').catch(() => []),
    savedPdf(),
    savedPdf(true),
  ]);
  const st = useIntelligenceStore.getState();
  const trs = transcripts.map((t) => ({ ...t, language: 'en' }));
  const known = new Set(trs.map((t) => t.takeId));
  const merged = [...st.transcripts.filter((t) => !known.has(t.takeId)), ...trs];
  const doc = saved?.doc?.scenes?.length || (pdf && saved?.doc) ? saved.doc : st.sidesDoc;
  useIntelligenceStore.setState({
    transcripts: merged,
    sidesDoc: linkAll(doc, merged),
    pinnedCues: saved?.cues ?? st.pinnedCues,
    sidesPdf: pdf ?? st.sidesPdf,
    showPdf: pdf ? true : st.showPdf,
    callSheetPdf: callSheetPdf ?? st.callSheetPdf,
    callSheetName: saved?.callSheetName ?? st.callSheetName,
  });
}

/** Save the session whenever the script or cues change (main window only). */
export function startSidesPersistence(): () => void {
  if (!isTauriRuntime() || WINDOW_ORIGIN !== 'main') return () => undefined;
  let timer: ReturnType<typeof setTimeout> | null = null;
  return useIntelligenceStore.subscribe((s, prev) => {
    if (s.sidesDoc === prev.sidesDoc && s.pinnedCues === prev.pinnedCues && s.callSheetName === prev.callSheetName) return;
    if (!s.sidesDoc.scenes.length && !s.sidesPdf && !s.callSheetPdf && !prev.callSheetPdf) return;
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      const session: SavedSession = { doc: s.sidesDoc, cues: s.pinnedCues, callSheetName: s.callSheetName };
      void invoke('save_sides_session', { session, origin: WINDOW_ORIGIN }).catch(notSaved('SCRIPT AND CUES'));
    }, 300);
  });
}

const sameBytes = (a: Uint8Array | null, b: Uint8Array | null) =>
  a === b || (a !== null && b !== null && a.length === b.length && a.every((v, i) => v === b[i]));

/** Pop-out: fetch the saved PDF so the original pages are there too. */
export async function loadPdfIntoStore(): Promise<void> {
  const [sidesPdf, callSheetPdf] = await Promise.all([savedPdf(), savedPdf(true)]);
  useIntelligenceStore.setState((s) => ({
    // The same pages again must not send this window back to the top.
    sidesPdf: sameBytes(s.sidesPdf, sidesPdf) ? s.sidesPdf : sidesPdf,
    callSheetPdf: sameBytes(s.callSheetPdf, callSheetPdf) ? s.callSheetPdf : callSheetPdf,
    showPdf: sidesPdf !== null && (s.sidesPdf === null || s.showPdf),
  }));
}
