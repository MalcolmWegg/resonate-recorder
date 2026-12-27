/**
 * Songs and sample pads are there again after a restart. The recorder keeps a copy of each file
 * (`songs.rs`); the list is kept with the other things the screens remember.
 */
import { invoke } from '@tauri-apps/api/core';
import { remember, remembered } from '../stores/remember';
import { useDiagnosticsStore } from '../stores/diagnosticsStore';
import { useTransportStore } from '../stores/transportStore';
import { reportBackendError } from './backendSync';
import { isTauriRuntime } from './daemonClient';
import { registerSamplePadFile } from './playbackAudioEngine';
import { loadCueFile } from './showPlayer';
import type { ShowCueItem } from './types';

const LIST = 'resonate.songs.v1';
/** A bigger file is played, but not kept. */
const MAX_BYTES = 500_000_000;
const PIECE = 384 * 1024;
const MIME: Record<string, string> = { wav: 'audio/wav', mp3: 'audio/mpeg', flac: 'audio/flac' };

interface SavedPad {
  id: number;
  label: string;
  file: string;
}
interface SavedSongs {
  cues: ShowCueItem[];
  pads: SavedPad[];
}

const isMain = () => typeof window !== 'undefined' && !window.location.search.includes('popout');

const recording = () => useTransportStore.getState().transport === 'recording';
const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));

function toText(bytes: Uint8Array): string {
  let s = '';
  for (let i = 0; i < bytes.length; i += 8192) s += String.fromCharCode(...bytes.subarray(i, i + 8192));
  return btoa(s);
}

/** Piece by piece, one song after the other, and never while a take rolls. */
let queue: Promise<unknown> = Promise.resolve();

async function send(name: string, file: File): Promise<void> {
  for (let at = 0; at < file.size; at += PIECE) {
    while (recording()) await pause(500);
    const piece = toText(new Uint8Array(await file.slice(at, at + PIECE).arrayBuffer()));
    await invoke('keep_song', { name, at, piece, last: at + PIECE >= file.size });
    await pause(5);
  }
}

/** Keep a copy. Returns its name at once. */
export function keepSong(prefix: string, file: File): string | undefined {
  if (!isTauriRuntime()) return undefined;
  const ending = file.name.split('.').pop()?.toLowerCase() ?? '';
  const name = `${prefix}-${Date.now()}-${Math.random().toString(36).slice(2, 7)}.${ending}`;
  gone.delete(name);
  queue = queue.then(async () => {
    try {
      if (gone.has(name)) return;
      if (file.size > MAX_BYTES) throw new Error('the file is over 500 MB');
      await send(name, file);
      if (gone.has(name)) forgetSong(name);
    } catch (e) {
      const why = e instanceof Error ? e.message : String(e);
      reportBackendError(`${file.name} IS NOT KEPT, load it again after a restart: ${why}`, 'SONG_FILE');
      useDiagnosticsStore.getState().dropSongFile(name);
    }
  });
  return name;
}

/** Taken off the list, perhaps before it was sent. */
const gone = new Set<string>();

export function forgetSong(name: string | undefined): void {
  if (!name || !isTauriRuntime()) return;
  gone.add(name);
  void invoke('forget_song', { name }).catch(() => undefined);
}

async function loadSong(name: string): Promise<Blob> {
  const pieces: Uint8Array<ArrayBuffer>[] = [];
  for (let at = 0; ; ) {
    const piece = atob(await invoke<string>('load_song', { name, at }));
    if (piece.length === 0) return new Blob(pieces, { type: MIME[name.split('.').pop() ?? ''] });
    pieces.push(Uint8Array.from(piece, (c) => c.charCodeAt(0)));
    at += piece.length;
    await pause(5);
  }
}

function list(): SavedSongs {
  const { showCues, samplePads } = useDiagnosticsStore.getState();
  return {
    cues: showCues
      .filter((c) => c.file)
      .map((c) => ({ ...c, peaks: c.peaks.map((p) => Number(p.toFixed(2))) })),
    pads: samplePads.flatMap((p) => (p.file ? [{ id: p.id, label: p.label, file: p.file }] : [])),
  };
}

/** The list at once, then one song after the other. */
async function restore(): Promise<void> {
  const saved = remembered<Partial<SavedSongs>>(LIST, {});
  const cues = Array.isArray(saved.cues) ? saved.cues : [];
  const pads = Array.isArray(saved.pads) ? saved.pads : [];
  const store = useDiagnosticsStore.getState;
  const wait = (id: string) => store().setSongState(id, 'loading');
  cues.forEach((c) => {
    store().addCue(c);
    wait(c.id);
  });
  pads.forEach((p) => {
    store().setSamplePad(p.id, p.label, p.file);
    wait(p.file);
  });
  const load = async (key: string, file: string, use: (song: Blob) => unknown) => {
    try {
      await use(await loadSong(file));
      store().setSongState(key, null);
    } catch {
      store().setSongState(key, 'missing');
    }
  };
  for (const p of pads) {
    await load(p.file, p.file, (song) => {
      // Another file may have been dropped on it meanwhile.
      if (store().samplePads.find((x) => x.id === p.id)?.file === p.file) registerSamplePadFile(p.id, song);
    });
  }
  for (const c of cues) {
    if (c.file && store().showCues.some((x) => x.id === c.id)) await load(c.id, c.file, (song) => loadCueFile(c.id, song));
  }
}

/** Main window: bring the songs back, and keep the list as it changes. */
export function startSongs(): () => void {
  if (!isTauriRuntime() || !isMain()) return () => undefined;
  if (useDiagnosticsStore.getState().showCues.length === 0) void restore();
  let last = JSON.stringify(list());
  return useDiagnosticsStore.subscribe((s, prev) => {
    if (s.showCues === prev.showCues && s.samplePads === prev.samplePads) return;
    const now = list();
    const text = JSON.stringify(now);
    if (text === last) return;
    last = text;
    remember(LIST, now);
  });
}
