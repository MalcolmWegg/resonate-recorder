/** Songs and pads are there again after a restart, and can be taken off the list. */
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const rec = vi.hoisted(() => ({
  files: new Map<string, string>(),
  parts: new Map<string, string>(),
  kept: new Map<string, string>(),
  fail: '',
  unpacked: new Set<string>(),
}));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string, args: { name: string; at: number; piece: string; last: boolean }) => {
    if (rec.fail === cmd) throw new Error('drive full');
    const { name = '', at } = args ?? {};
    if (cmd === 'keep_song') {
      const old = at ? (rec.parts.get(name) ?? '') : '';
      if (old.length !== at) throw new Error('a piece is missing');
      rec.parts.set(name, old + atob(args.piece));
      if (args.last) rec.files.set(name, rec.parts.get(name) ?? '');
    }
    if (cmd === 'forget_song') rec.files.delete(name);
    if (cmd === 'load_song') {
      const f = rec.files.get(name);
      if (f === undefined) throw new Error('the file is gone');
      return Uint8Array.from(f.slice(at, at + 100_000), (c) => c.charCodeAt(0)).buffer;
    }
    return null;
  }),
}));
vi.mock('../ipc/daemonClient', async (original) => ({ ...(await original<object>()), isTauriRuntime: () => true }));
vi.mock('../stores/kept', async (original) => ({
  ...(await original<object>()),
  readKept: (k: string) => rec.kept.get(k) ?? null,
  keep: (k: string, v: string) => void rec.kept.set(k, v),
}));
vi.mock('../ipc/showPlayer', async (original) => ({
  ...(await original<object>()),
  loadCueFile: vi.fn(async (id: string, f: Blob) => {
    rec.unpacked.add(id);
    return { durationSec: f.size, peaks: [0.123456, 1], bpm: 90 };
  }),
  cueHasAudio: (id: string) => rec.unpacked.has(id),
  forgetCue: (id: string) => void rec.unpacked.delete(id),
  makeRoom: (_max: number, inUse: string[], canReload: (id: string) => boolean) =>
    rec.unpacked.forEach((id) => !inUse.includes(id) && canReload(id) && rec.unpacked.delete(id)),
}));

import { addCueFiles } from '../components/playback/cueFiles';
import { ShowPlaybackPanel } from '../components/playback/ShowPlaybackPanel';
import { padHasAudio } from '../ipc/playbackAudioEngine';
import { loadCueFile } from '../ipc/showPlayer';
import { startSongs } from '../ipc/songFiles';
import { EMPTY_PAD_LABEL, useDiagnosticsStore } from '../stores/diagnosticsStore';
import { useTransportStore } from '../stores/transportStore';

const store = useDiagnosticsStore.getState;
const file = (name: string, size: number) => {
  const f = new File([new Uint8Array(size)], name);
  // jsdom has no arrayBuffer().
  const part = (from: number, to: number) => ({
    arrayBuffer: async () => new Uint8Array(Math.min(to, size) - from).map((_, i) => (from + i) % 251).buffer,
  });
  Object.assign(f, { ...part(0, size), slice: part });
  return f;
};
const titles = () => store().showCues.map((c) => c.title);
let stop = () => {};
function empty() {
  stop();
  store().showCues.forEach((c) => store().removeCue(c.id));
  store().samplePads.forEach((p) => store().clearSamplePad(p.id));
  useDiagnosticsStore.setState({ songStates: {}, activeCueId: '' });
}
const restart = () => {
  empty();
  stop = startSongs();
};

beforeEach(() => {
  URL.createObjectURL = () => 'blob:x';
  URL.revokeObjectURL = () => undefined;
  rec.files.clear();
  rec.kept.clear();
  rec.fail = '';
  restart();
});
afterEach(empty);

const drop = (label: string, f: File) =>
  fireEvent.drop(screen.getAllByText(label)[0], { dataTransfer: { files: [f] } });

it('brings songs and pads back after a restart', async () => {
  render(<ShowPlaybackPanel />);
  await act(async () => void (await addCueFiles([file('one.wav', 10), file('two.mp3', 20)])));
  act(() => store().setCueBpm(77));
  drop(EMPTY_PAD_LABEL, file('door.v2.wav', 5));
  expect(store().samplePads[0].file).toMatch(/^pad-1-.*\.wav$/);
  await waitFor(() => expect(rec.files.size).toBe(3));
  act(restart);
  expect(titles()).toEqual(['01 — ONE', '02 — TWO']);
  expect(store().showCues[0]).toMatchObject({ bpm: 77, durationSec: 10, peaks: [0.12, 1] });
  expect(screen.getAllByText('LOADING').length).toBeGreaterThan(0);
  await waitFor(() => expect(store().songStates).toEqual({}));
  expect(vi.mocked(loadCueFile).mock.lastCall?.[0]).toBe(store().showCues[1].id);
  expect(vi.mocked(loadCueFile).mock.lastCall?.[1].size).toBe(20);
  expect(store().samplePads[0].label).toBe('DOOR.V2');
  expect(padHasAudio(1)).toBe(true);
});

it('says which file is missing, and still loads the others', async () => {
  await addCueFiles([file('one.wav', 10), file('two.wav', 20)]);
  await waitFor(() => expect(rec.files.size).toBe(2));
  rec.files.delete(store().showCues[0].file ?? '');
  render(<ShowPlaybackPanel />);
  act(restart);
  await waitFor(() => expect(store().songStates).toEqual({ [store().showCues[0].id]: 'missing' }));
  expect(screen.getByText('FILE MISSING')).toBeInTheDocument();
});

it('fetches only the song picked and the next one, and the others when they are picked', async () => {
  await addCueFiles(['a.wav', 'b.wav', 'c.wav', 'd.wav'].map((n) => file(n, 9)));
  await waitFor(() => expect(rec.files.size).toBe(4));
  act(restart);
  const ids = store().showCues.map((c) => c.id);
  const inMemory = () => ids.map((id) => (rec.unpacked.has(id) ? 1 : 0)).join('');
  await waitFor(() => expect(inMemory()).toBe('1100'));
  act(() => store().selectCue(ids[3]));
  expect(store().songStates).toEqual({ [ids[3]]: 'loading' });
  await waitFor(() => expect(inMemory()).toBe('0001'));
  // Picked and left at once: not unpacked.
  vi.mocked(loadCueFile).mockClear();
  act(() => store().selectCue(ids[0]));
  act(() => store().selectCue(ids[2]));
  await waitFor(() => expect(inMemory()).toBe('0011'));
  await waitFor(() => expect(store().songStates).toEqual({}));
  expect(vi.mocked(loadCueFile).mock.calls.map((c) => c[0])).toEqual([ids[2]]);
});

it('a song the recorder has no copy of stays in memory', async () => {
  rec.fail = 'keep_song';
  await addCueFiles(['a.wav', 'b.wav', 'c.wav'].map((n) => file(n, 9)));
  await waitFor(() => expect(store().showCues.every((c) => !c.file)).toBe(true));
  act(() => store().selectCue(store().showCues[0].id));
  await new Promise((r) => setTimeout(r, 30));
  expect(rec.unpacked.size).toBe(3);
});

it('takes a song away with the second press, counts anew, and it stays away', async () => {
  render(<ShowPlaybackPanel />);
  await act(async () => void (await addCueFiles(['a.wav', 'b.wav', 'c.wav'].map((n) => file(n, 9)))));
  fireEvent.click(screen.getByLabelText('Remove 01 — A'));
  expect(titles()).toHaveLength(3);
  fireEvent.click(screen.getByLabelText('Yes, remove 01 — A'));
  expect(titles()).toEqual(['01 — B', '02 — C']);
  expect(store().activeCueId).toBe(store().showCues[0].id);
  await waitFor(() => expect(rec.files.size).toBe(2));
  act(restart);
  expect(titles()).toEqual(['01 — B', '02 — C']);
});

it('keeps only the last file dropped on a pad, and none once it is emptied', async () => {
  render(<ShowPlaybackPanel />);
  drop(EMPTY_PAD_LABEL, file('first.wav', 5));
  drop('FIRST', file('second.wav', 6));
  await waitFor(() => expect([...rec.files.keys()]).toEqual([store().samplePads[0].file]));
  expect(store().samplePads[0].label).toBe('SECOND');
  fireEvent.click(screen.getByLabelText('Remove SECOND'));
  fireEvent.click(screen.getByLabelText('Yes, remove SECOND'));
  expect(store().samplePads[0].label).toBe(EMPTY_PAD_LABEL);
  expect(padHasAudio(1)).toBe(false);
  expect(rec.files.size).toBe(0);
});

it('plays a song it could not keep, and says so', async () => {
  rec.fail = 'keep_song';
  await addCueFiles([file('one.wav', 10)]);
  expect(titles()).toEqual(['01 — ONE']);
  await waitFor(() => expect(store().showCues[0].file).toBeUndefined());
  expect(useTransportStore.getState().banners.find((b) => b.code === 'SONG_FILE')?.message).toContain('one.wav IS NOT KEPT');
  act(restart);
  expect(titles()).toEqual([]);
});

it('sends a big song in pieces, and none of them while a take rolls', async () => {
  rec.parts.clear();
  useTransportStore.setState({ transport: 'recording' });
  await addCueFiles([file('long.wav', 1_000_000)]);
  await new Promise((r) => setTimeout(r, 700));
  expect(rec.parts.size).toBe(0);
  useTransportStore.setState({ transport: 'idle' });
  await waitFor(() => expect(rec.files.size).toBe(1), { timeout: 3000 });
  const [song] = [...rec.files.values()];
  expect(song.length).toBe(1_000_000);
  expect(song.charCodeAt(999_999)).toBe(999_999 % 251);
});
