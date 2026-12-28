/**
 * Songs and sample pads are there again after a restart. The recorder keeps a copy of each file
 * (`songs.rs`); the list is kept with the other things the screens remember. Only the song picked,
 * the next one and the last ones used are in memory, the others are fetched when picked.
 */
import { invoke } from '@tauri-apps/api/core';
import { remember, remembered } from '../stores/remember';
import { useDiagnosticsStore } from '../stores/diagnosticsStore';
import { useTransportStore } from '../stores/transportStore';
import { reportBackendError } from './backendSync';
import { isTauriRuntime } from './daemonClient';
import { startAfresh } from './cartSound';
import { usePlayToStore } from '../stores/playToStore';
import { registerSamplePadFile } from './playbackAudioEngine';
import { cueHasAudio, forgetCue, handOverCues, loadCueFile, makeRoom } from './showPlayer';
import type { ShowCueItem } from './types';

const LIST = 'resonate.songs.v1';
/** A bigger file is played, but not kept. */
const MAX_BYTES = 500_000_000;
const PIECE = 384 * 1024;
/** Unpacked songs in memory, about 13 minutes of them. */
const MAX_UNPACKED = 300_000_000;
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
      else {
        copied.add(name);
        tidy();
      }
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
/** The recorder has all of it: it can leave the memory. */
const copied = new Set<string>();

export function forgetSong(name: string | undefined): void {
  if (!name || !isTauriRuntime()) return;
  gone.add(name);
  void invoke('forget_song', { name }).catch(() => undefined);
}

/** Null: not wanted any more. */
async function loadSong(name: string, wanted: () => boolean): Promise<Blob | null> {
  const pieces: Uint8Array<ArrayBuffer>[] = [];
  for (let at = 0; ; ) {
    if (!wanted()) return null;
    const piece = new Uint8Array(await invoke<ArrayBuffer>('load_song', { name, at }));
    if (piece.length === 0) return new Blob(pieces, { type: MIME[name.split('.').pop() ?? ''] });
    pieces.push(piece);
    at += piece.length;
    await pause(5);
  }
}

/** The song picked, and the one after it. */
function needed(): ShowCueItem[] {
  const { showCues, activeCueId } = useDiagnosticsStore.getState();
  const at = showCues.findIndex((c) => c.id === activeCueId);
  return at < 0 ? [] : showCues.slice(at, at + 2);
}

function tidy(): void {
  const files = new Map(useDiagnosticsStore.getState().showCues.map((c) => [c.id, c.file]));
  makeRoom(
    MAX_UNPACKED,
    needed().map((c) => c.id),
    (id) => copied.has(files.get(id) ?? ''),
  );
}

let fetching = false;

/** Fetch the songs needed now that are not in memory, one after the other. */
async function fetchNeeded(): Promise<void> {
  if (fetching) return;
  fetching = true;
  const store = useDiagnosticsStore.getState;
  const isNeeded = (id: string) => needed().some((c) => c.id === id);
  const next = () =>
    needed().find((c) => c.file && copied.has(c.file) && !cueHasAudio(c.id) && store().songStates[c.id] !== 'missing');
  try {
    for (let c = next(); c?.file; c = next()) {
      const { id, file } = c;
      store().setSongState(id, 'loading');
      try {
        const song = await loadSong(file, () => isNeeded(id));
        if (song) await loadCueFile(id, song);
        store().setSongState(id, null);
      } catch {
        store().setSongState(id, 'missing');
      }
      // Taken off the list meanwhile.
      if (!store().showCues.some((x) => x.id === id)) {
        forgetCue(id);
        store().setSongState(id, null);
      }
    }
  } finally {
    fetching = false;
  }
  tidy();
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

/** The list at once, then the pads and the songs needed first. */
async function restore(): Promise<void> {
  const saved = remembered<Partial<SavedSongs>>(LIST, {});
  const cues = Array.isArray(saved.cues) ? saved.cues : [];
  const pads = Array.isArray(saved.pads) ? saved.pads : [];
  const store = useDiagnosticsStore.getState;
  cues.forEach((c) => {
    if (c.file) copied.add(c.file);
    store().addCue(c);
  });
  pads.forEach((p) => {
    store().setSamplePad(p.id, p.label, p.file);
    store().setSongState(p.file, 'loading');
  });
  void fetchNeeded();
  for (const p of pads) {
    // Another file may have been dropped on it meanwhile.
    const isThere = () => store().samplePads.find((x) => x.id === p.id)?.file === p.file;
    try {
      const sound = await loadSong(p.file, isThere);
      if (sound && isThere()) registerSamplePadFile(p.id, sound);
      store().setSongState(p.file, null);
    } catch {
      store().setSongState(p.file, 'missing');
    }
  }
  // The others are not fetched yet, but say now which are gone.
  for (const { id, file } of cues) {
    if (!file || cueHasAudio(id) || store().songStates[id]) continue;
    try {
      await invoke('load_song', { name: file, at: 0 });
    } catch {
      if (store().showCues.some((x) => x.id === id)) store().setSongState(id, 'missing');
    }
    await pause(5);
  }
}

/** Main window: bring the songs back, and keep the list as it changes. */
export function startSongs(): () => void {
  if (!isTauriRuntime() || !isMain()) return () => undefined;
  void startAfresh();
  void usePlayToStore.getState().look().then(handOverCues);
  if (useDiagnosticsStore.getState().showCues.length === 0) void restore();
  let last = JSON.stringify(list());
  return useDiagnosticsStore.subscribe((s, prev) => {
    if (s.activeCueId !== prev.activeCueId || s.showCues !== prev.showCues) void fetchNeeded();
    if (s.showCues === prev.showCues && s.samplePads === prev.samplePads) return;
    const now = list();
    const text = JSON.stringify(now);
    if (text === last) return;
    last = text;
    remember(LIST, now);
  });
}
