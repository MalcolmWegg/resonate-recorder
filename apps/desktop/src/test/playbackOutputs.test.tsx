/** Songs, pads, click and thumper on the cart's own outputs, and the settings for it. */
import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

type Args = Record<string, unknown>;
const rec = vi.hoisted(() => ({
  calls: [] as Array<[string, Args | Uint8Array | undefined, Record<string, string> | undefined]>,
  playing: [] as Array<{ name: string; posSecs: number }>,
  fail: '',
  settings: {} as Record<string, unknown>,
}));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string, args?: Args | Uint8Array, more?: { headers: Record<string, string> }) => {
    rec.calls.push([cmd, args, more?.headers]);
    if (rec.fail === cmd) throw 'HW OUT is off';
    if (cmd === 'playing_sounds') return rec.playing;
    if (cmd === 'set_play_to') rec.settings = (args as { settings: Record<string, unknown> }).settings;
    if (cmd.endsWith('_play_to')) return { settings: rec.settings, outputs: 16, problem: null };
    return null;
  }),
}));
vi.mock('../ipc/daemonClient', async (original) => ({
  ...(await original<object>()),
  invokeBridge: async (cmd: string, args?: Args) => (await import('@tauri-apps/api/core')).invoke(cmd, args),
}));

const RATE = 48_000;
const buffer = (secs: number, value = 0.5) => ({
  length: secs * RATE,
  duration: secs,
  numberOfChannels: 2,
  sampleRate: RATE,
  getChannelData: (c: number) => new Float32Array(secs * RATE).fill(c ? -1 : value),
});
const web = vi.hoisted(() => ({ started: 0 }));
class FakeContext {
  state = 'running';
  currentTime = 0;
  destination = {};
  decodeAudioData = async () => buffer(10);
  createBufferSource = () => ({
    playbackRate: { value: 1 }, connect: () => undefined, stop: () => undefined,
    start: () => { web.started += 1; },
  });
}

import { PlaybackOutputsCard } from '../components/settings/PlaybackOutputsCard';
import { WhereItPlays } from '../components/playback/WhereItPlays';
import { forgetSamplePad, playClickPulse, playThumperPulse, registerSamplePadFile, triggerSamplePadAudio } from '../ipc/playbackAudioEngine';
import { cuePositionSec, forgetCue, loadCueFile, playCue, stopCue } from '../ipc/showPlayer';
import { usePlayToStore, type PlayTo } from '../stores/playToStore';
import { useTransportStore } from '../stores/transportStore';

const HERE: PlayTo = { takes: 'headphones', takesPair: 1, firstTrack: 1, songs: false, songsPair: 1, click: 0, thumper: 0, songTc: 0 };
const PLAIN = { fadeInSec: 0, startTc: '01:00:00:00' };
const extras = { fadeInSecs: 0, startTc: '01:00:00:00' };
const file = { arrayBuffer: async () => new ArrayBuffer(8) } as Blob;
const sent = (cmd: string) => rec.calls.filter(([c]) => c === cmd);
const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const warned = () => useTransportStore.getState().banners.find((b) => b.code === 'CART_SOUND')?.message;
const use = (part: Partial<PlayTo>) => {
  rec.settings = { ...HERE, ...part };
  usePlayToStore.setState({ dto: { settings: { ...HERE, ...part }, outputs: 16, problem: null } });
};

beforeEach(async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'setInterval', 'clearInterval', 'clearTimeout', 'performance'] });
  (window as unknown as { AudioContext: unknown }).AudioContext = FakeContext;
  URL.createObjectURL = () => 'blob:x';
  URL.revokeObjectURL = () => undefined;
  Object.assign(rec, { calls: [], playing: [], fail: '' });
  web.started = 0;
  useTransportStore.setState({ banners: [] });
  use({ songs: true, songsPair: 9 });
});
afterEach(async () => {
  forgetCue('a');
  forgetSamplePad(1);
  await wait(1100);
  vi.useRealTimers();
});

it('hands a song over once, plays it from the place asked for, and stops it', async () => {
  await loadCueFile('a', file);
  await wait(10);
  const pieces = sent('load_sound');
  expect(pieces.map(([, , h]) => [h?.['x-at'], h?.['x-last']])).toEqual([['0', '0'], ['524288', '1']]);
  const bytes = pieces.reduce((n, [, b]) => n + (b as Uint8Array).length, 0);
  expect(bytes).toBe(10 * RATE * 2 * 2);
  expect([...new Int16Array((pieces[0][1] as Uint8Array).buffer).slice(0, 2)]).toEqual([16384, -32767]);

  expect(playCue('a', 2, 50, null, PLAIN)).toBe(true);
  expect(cuePositionSec()).toBe(2);
  await wait(10);
  expect(sent('play_sound')[0][1]).toEqual({ name: 'cue-a', fromSecs: 2, speed: 0.5, repeatSecs: null, extras });
  expect(web.started).toBe(0);
  rec.playing = [{ name: 'cue-a', posSecs: 2.5 }];
  await wait(1000);
  expect(cuePositionSec()).toBeCloseTo(2.5, 1);
  stopCue();
  expect(cuePositionSec()).toBeNull();
  await wait(10);
  expect(sent('stop_sound')[0][1]).toEqual({ name: 'cue-a', fadeSecs: 0 });
  expect(sent('load_sound')).toHaveLength(2);
});

it('a STOP right after PLAY leaves nothing playing', async () => {
  await loadCueFile('a', file);
  playCue('a', 0, 100, null, PLAIN);
  stopCue();
  await wait(50);
  expect(sent('play_sound')).toHaveLength(0);
});

it('the end of a song is no fault, but outputs that close are told', async () => {
  await loadCueFile('a', file);
  playCue('a', 9.2, 100, null, PLAIN);
  await wait(2500);
  expect(cuePositionSec()).toBeNull();
  expect(warned()).toBeUndefined();

  playCue('a', 0, 100, null, PLAIN);
  await wait(1100);
  expect(cuePositionSec()).toBeNull();
  expect(warned()).toContain('HW OUT was switched off');
});

it('says why a song is not heard', async () => {
  await loadCueFile('a', file);
  rec.fail = 'play_sound';
  playCue('a', 0, 100, null, PLAIN);
  await wait(50);
  expect(cuePositionSec()).toBeNull();
  expect(warned()).toContain('HW OUT is off');
});

it('pads, click and thumper go the same way', async () => {
  registerSamplePadFile(1, file);
  const ended = vi.fn();
  expect(triggerSamplePadAudio(1, true, ended)).toBe(true);
  await wait(50);
  // To the end of the sound: "for ever" is no number that can be sent.
  expect(sent('play_sound')[0][1]).toEqual({ name: 'pad-1', fromSecs: 0, speed: 1, repeatSecs: [0, 10], extras: { fadeInSecs: 0 } });
  expect(triggerSamplePadAudio(1, true, ended)).toBe(false);
  playThumperPulse(45, true);
  playClickPulse(false);
  await wait(50);
  expect(sent('stop_sound')).toHaveLength(1);
  expect(sent('play_beat').map(([, a]) => a)).toEqual([
    { thumperHz: 45, accent: true },
    { thumperHz: null, accent: false },
  ]);
  use({});
  playClickPulse(false);
  expect(sent('play_beat')).toHaveLength(2);
});

it('is chosen in the settings, and the playback screen says it', async () => {
  use({});
  render(<><PlaybackOutputsCard /><WhereItPlays /></>);
  await wait(10);
  expect(screen.getByText(/DEFAULT OUTPUT$/, { selector: 'span' })).toBeInTheDocument();
  const pick = async (label: string, value: string) => {
    fireEvent.change(screen.getByLabelText(label), { target: { value } });
    await wait(10);
  };
  await pick('TAKES PLAY ON', 'tracks');
  await pick('OUTPUT FOR INPUT 1', '9');
  expect(screen.getByText(/FROM INPUT 2 ON OUT 10/)).toBeInTheDocument();
  await loadCueFile('a', file);
  expect(sent('load_sound')).toHaveLength(0);
  await pick('SONGS AND PADS PLAY ON', 'cart');
  expect(sent('load_sound').length).toBeGreaterThan(0);
  await pick('OUTPUTS FOR SONGS', '11');
  await pick('CLICK', '13');
  expect(rec.settings).toEqual({ ...HERE, takes: 'tracks', firstTrack: 9, songs: true, songsPair: 11, click: 13 });
  expect(screen.getByText('CUE AND PADS PLAY ON OUT 11/12 OF THE CART')).toBeInTheDocument();
  await pick('TIMECODE OF THE SONG (LTC)', '15');
  expect(rec.settings).toMatchObject({ songTc: 15 });
  expect(screen.getByText('CLICK ON OUT 13, SONG TIMECODE ON OUT 15')).toBeInTheDocument();
  rec.fail = 'set_play_to';
  await pick('CLICK', '14');
  expect(screen.getByRole('alert')).toHaveTextContent('NOT CHANGED');
  expect(screen.getByLabelText('CLICK')).toHaveValue('13');
});
