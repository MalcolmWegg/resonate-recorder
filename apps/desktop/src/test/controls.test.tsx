/**
 * Desktop mode: controls that did nothing, did too much, or showed something else than the
 * recorder does. `@tauri-apps/api` is mocked.
 */
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();
const closeMock = vi.fn(async () => undefined);
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ close: closeMock }) }));

import { NumberField } from '../components/common/NumberField';
import { UpdateRuntimeCard } from '../components/settings/UpdateRuntimeCard';
import { WhisperModelsCard } from '../components/settings/WhisperModelsCard';
import { SlateKeypadModal } from '../components/slate/SlateKeypadModal';
import { DpcTelemetryPill } from '../components/top-bar/DpcTelemetryPill';
import { useHotkeys } from '../hooks/useHotkeys';
import { applySnapshot, resetBackendSyncForTests } from '../ipc/backendSync';
import { DEFAULT_RUNTIME_ENV, DEFAULT_WHISPER_CATALOG } from '../ipc/runtimeDefaults';
import { createInitialSnapshot } from '../ipc/seedData';
import { clearClipsAction } from '../stores/actions';
import { testHeadphones } from '../stores/headphoneTest';
import { useLayoutStore } from '../stores/layoutStore';
import { useMonitorStore } from '../stores/monitorStore';
import { remembered } from '../stores/remember';
import { useSlateStore } from '../stores/slateStore';
import { useTracksStore } from '../stores/tracksStore';
import { withView } from '../stores/trackView';
import { useTransportStore } from '../stores/transportStore';

const win = window as unknown as { __TAURI_INTERNALS__?: object };
const seed = createInitialSnapshot();
const calls = (cmd: string) => invokeMock.mock.calls.filter(([c]) => c === cmd);
const told = (code: string) =>
  useTransportStore.getState().banners.find((b) => b.code === code)?.message;
const press = (key: string, more: object = {}) =>
  fireEvent.keyDown(document.body, { key, code: key === ' ' ? 'Space' : key, ...more });
const track = (i: number) => useTracksStore.getState().tracks[i];

function Cart() {
  useHotkeys();
  return <SlateKeypadModal />;
}

beforeEach(() => {
  win.__TAURI_INTERNALS__ = {};
  resetBackendSyncForTests();
  localStorage.clear();
  closeMock.mockClear();
  invokeMock.mockReset();
  invokeMock.mockImplementation(async () => null);
  useTransportStore.setState({ transport: 'idle', banners: [], toneActive: false });
  useSlateStore.setState({ roll: 'A001', scene: '7', take: 3, wildArmed: false, keypadOpen: false });
  useLayoutStore.setState({ guestLocked: false });
  useTracksStore.setState({ tracks: seed.tracks });
});

afterEach(() => {
  resetBackendSyncForTests();
  delete win.__TAURI_INTERNALS__;
});

describe('slate keypad', () => {
  const type = (keys: string[]) => keys.forEach((k) => press(k));

  it('takes the keyboard, and Space does not start a take behind it', async () => {
    render(<Cart />);
    act(() => useSlateStore.getState().openKeypad({ kind: 'slate_scene' }, ''));
    type(['1', '2', 'x', 'Backspace', ' ', 'a']);
    expect(screen.getByTestId('keypad-readout')).toHaveTextContent('12A');
    type(['Enter']);
    expect(useSlateStore.getState()).toMatchObject({ scene: '12A', keypadOpen: false });
    await act(async () => void (await new Promise((r) => setTimeout(r, 20))));
    expect(calls('start_record')).toHaveLength(0);
    type([' ']);
    await waitFor(() => expect(calls('start_record')).toHaveLength(1));
  });

  it('closes on Escape and takes only digits for a take number', () => {
    render(<Cart />);
    act(() => useSlateStore.getState().openKeypad({ kind: 'slate_take' }, ''));
    type(['4', 'b', '2']);
    expect(screen.getByTestId('keypad-readout')).toHaveTextContent('42');
    type(['Escape']);
    expect(useSlateStore.getState()).toMatchObject({ take: 3, keypadOpen: false });
  });
});

describe('hotkeys', () => {
  it('close the window with Ctrl+Q, but never while a take rolls', () => {
    render(<Cart />);
    press('q', { ctrlKey: true });
    expect(closeMock).toHaveBeenCalledTimes(1);
    useTransportStore.setState({ transport: 'recording' });
    press('q', { ctrlKey: true });
    expect(closeMock).toHaveBeenCalledTimes(1);
    expect(told('CLOSE_GUARD')).toBeTruthy();
  });

  it('only roll, stop and talk behind the guest lock', async () => {
    useLayoutStore.setState({ guestLocked: true });
    render(<Cart />);
    press('w', { ctrlKey: true });
    press('n', { ctrlKey: true });
    press('f', { ctrlKey: true });
    expect(useSlateStore.getState()).toMatchObject({ wildArmed: false, take: 3 });
    expect(calls('mark_false_take')).toHaveLength(0);
    press(' ');
    await waitFor(() => expect(calls('start_record')).toHaveLength(1));
  });
});

describe('tracks', () => {
  it('show the old value and the reason when the recorder refuses a change', async () => {
    const before = track(2).gainDb;
    invokeMock.mockImplementation(async () => {
      throw 'not now';
    });
    useTracksStore.getState().setTrackGain(2, before + 6);
    expect(track(2).gainDb).toBe(before + 6);
    await waitFor(() => expect(track(2).gainDb).toBe(before));
    expect(told('TRACK')).toBe('not now');
  });

  it('send the stereo link and the automix weight to the recorder', () => {
    const linked = track(4).stereoLinkedNext;
    useTracksStore.getState().toggleStereoLink(4);
    useTracksStore.getState().setDuganWeight(4, 40);
    expect(calls('set_track_dsp').map(([, a]) => a)).toEqual([
      { patch: { index: 4, stereoLinkedNext: !linked } },
      { patch: { index: 4, duganWeightDb: 12 } },
    ]);
  });

  it('show the links and weights the recorder has', () => {
    const tracks = seed.tracks.map((t) => ({ ...t, stereoLinkedNext: t.index === 4, duganWeightDb: 3 }));
    applySnapshot({ ...seed, tracks });
    expect([track(0).stereoLinkedNext, track(4).stereoLinkedNext]).toEqual([false, true]);
    expect(track(7).duganWeightDb).toBe(3);
  });

  it('are still hidden after a restart', () => {
    useTracksStore.getState().toggleHideTrack(5);
    expect(withView(seed.tracks).filter((t) => t.hidden).map((t) => t.index)).toEqual([5]);
    useTracksStore.getState().showAllTracks();
    expect(withView(seed.tracks).some((t) => t.hidden)).toBe(false);
  });

  it('clear the clip in the recorder when one meter is clicked', () => {
    clearClipsAction(3);
    expect(calls('clear_all_clips')).toHaveLength(1);
  });
});

describe('settings', () => {
  it('are kept on this computer: solo mode, quick notes, timecode size', () => {
    useMonitorStore.getState().setSoloMode('ADDITIVE');
    useSlateStore.getState().setNoteBank(['Dog barks']);
    useLayoutStore.getState().setTcFontSize(64);
    expect(remembered('resonate.soloMode.v1', '')).toBe('ADDITIVE');
    expect(remembered('resonate.noteBank.v1', [])).toEqual(['Dog barks']);
    expect(remembered<{ tcFontSize?: number }>('resonate.layout.v1', {}).tcFontSize).toBe(64);
  });

  it('take a typed number when it is complete', () => {
    const onApply = vi.fn();
    render(<NumberField value={90} min={40} max={240} onApply={onApply} ariaLabel="BPM" className="" />);
    const field = screen.getByLabelText('BPM');
    for (const value of ['1', '12', '120']) fireEvent.change(field, { target: { value } });
    expect(onApply).not.toHaveBeenCalled();
    fireEvent.blur(field);
    expect(onApply.mock.calls).toEqual([[120]]);
    fireEvent.change(field, { target: { value: '900' } });
    fireEvent.blur(field);
    expect(onApply).toHaveBeenCalledTimes(1);
    expect(field).toHaveValue(90);
  });

  it('show the version and the models of this machine', async () => {
    const models = DEFAULT_WHISPER_CATALOG.map((m) => ({ ...m, installed: m.id === 'base.en' }));
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'get_runtime_env') return { ...DEFAULT_RUNTIME_ENV, version: '9.8.7' };
      if (cmd === 'get_whisper_models') return models;
      throw 'the file is in use';
    });
    render(<UpdateRuntimeCard />);
    render(<WhisperModelsCard />);
    expect(await screen.findByText(/v9\.8\.7/)).toBeInTheDocument();
    fireEvent.click(await screen.findByRole('button', { name: 'Remove base.en' }));
    expect(await screen.findByText(/the file is in use/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Remove base.en' })).toBeEnabled();
    fireEvent.click(screen.getByRole('button', { name: 'CHECK FOR UPDATE' }));
    expect(await screen.findByText(/Update check failed/)).toBeInTheDocument();
  });

  it('test the headphones with the tone of the recorder, for one second', async () => {
    vi.useFakeTimers();
    let on = false;
    invokeMock.mockImplementation(async () => ({ toneActive: (on = !on) }));
    const done = testHeadphones();
    await vi.advanceTimersByTimeAsync(500);
    expect([calls('toggle_tone').length, on]).toEqual([1, true]);
    await vi.advanceTimersByTimeAsync(600);
    await done;
    expect([calls('toggle_tone').length, on]).toEqual([2, false]);
    vi.useRealTimers();
  });

  it('do not call a cart without an interface healthy', () => {
    render(<DpcTelemetryPill />);
    expect(screen.getByText('DPC --')).toBeInTheDocument();
  });
});
