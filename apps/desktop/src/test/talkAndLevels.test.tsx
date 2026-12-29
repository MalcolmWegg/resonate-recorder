/**
 * The mic keys, the IFB feed switch and the output levels must show and do what the recorder does.
 */
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

import { HwOutKeys } from '../components/common/HwOutKeys';
import { SyncBeepKey } from '../components/common/SyncBeepKey';
import { TalkKey } from '../components/common/TalkKey';
import { MasterBusSection } from '../components/mixer/MasterBusSection';
import { MixerFaderStrip } from '../components/mixer/MixerFaderStrip';
import { CrosspointMatrix } from '../components/patchbay/CrosspointMatrix';
import { OutputMatrixPanel } from '../components/patchbay/OutputMatrixPanel';
import { useHotkeys } from '../hooks/useHotkeys';
import { getLatestMeterFrame, publishMeterFrame } from '../ipc/meterBus';
import { createInitialSnapshot, stepVirtualMeters } from '../ipc/virtualSim';
import type { MeterFrame } from '../ipc/types';
import { useOutputMatrixStore } from '../stores/outputMatrixStore';
import { HOLD_MS } from '../stores/talkPress';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

const clean = useOutputMatrixStore.getState().matrix;
const emptyFrame = getLatestMeterFrame();
const silent = (n: number) => Array.from({ length: n }, () => -96);
const matrix = () => useOutputMatrixStore.getState().matrix;
const open = () => [matrix().slateActive, matrix().privateLineActive];
const told = (code: string) => useTransportStore.getState().banners.find((b) => b.code === code)?.message;
const settle = () => act(() => vi.advanceTimersByTimeAsync(0));

function Keys() {
  useHotkeys();
  return (
    <>
      <TalkKey talk="slate" />
      <TalkKey talk="private_line" />
    </>
  );
}

beforeEach(() => {
  invokeMock.mockReset();
  useOutputMatrixStore.setState({ matrix: { ...clean, enabled: true } });
  useTracksStore.setState({ tracks: createInitialSnapshot().tracks });
  useTransportStore.setState({ transport: 'idle', banners: [] });
  publishMeterFrame(emptyFrame);
});

it('SYNC BEEP asks the recorder for one, and says why there is none', async () => {
  (window as unknown as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__ = {};
  render(<SyncBeepKey />);
  const key = screen.getByRole('button', { name: 'SYNC BEEP' });
  invokeMock.mockResolvedValueOnce(null);
  fireEvent.click(key);
  expect(invokeMock).toHaveBeenLastCalledWith('sync_beep');
  invokeMock.mockRejectedValueOnce('no audio interface is open');
  fireEvent.click(key);
  await waitFor(() => expect(told('TALKBACK')).toContain('no audio interface is open'));
  delete (window as unknown as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__;
});

describe('SLATE and PRIVATE LINE keys', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
    delete (window as unknown as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__;
  });

  const press = async (key: HTMLElement, ms: number) => {
    fireEvent.pointerDown(key, { button: 0 });
    await act(() => vi.advanceTimersByTimeAsync(ms));
    fireEvent.pointerUp(key, { button: 0 });
    await settle();
  };

  it('stays open after a tap until the next tap', async () => {
    render(<Keys />);
    await press(screen.getByRole('button', { name: 'PL IFB' }), 80);
    expect(open()).toEqual([false, true]);
    const key = screen.getByRole('button', { name: 'PL IFB ON' });
    expect(key).toHaveAttribute('aria-pressed', 'true');
    await press(key, 80);
    expect(open()).toEqual([false, false]);
  });

  it('is open only while held', async () => {
    render(<Keys />);
    const key = screen.getByRole('button', { name: 'SLATE' });
    fireEvent.pointerDown(key, { button: 0 });
    await settle();
    expect(open()).toEqual([true, false]);
    await act(() => vi.advanceTimersByTimeAsync(HOLD_MS));
    fireEvent.pointerUp(key, { button: 0 });
    await settle();
    expect(open()).toEqual([false, false]);
  });

  it('works from F7 and F8, ignoring key repeat', async () => {
    render(<Keys />);
    fireEvent.keyDown(window, { key: 'F7' });
    fireEvent.keyDown(window, { key: 'F7', repeat: true });
    fireEvent.keyUp(window, { key: 'F7' });
    await settle();
    expect(open()).toEqual([false, true]);
    fireEvent.keyDown(window, { key: 'F8' });
    await settle();
    expect(open()).toEqual([true, false]);
    await act(() => vi.advanceTimersByTimeAsync(HOLD_MS));
    fireEvent.keyUp(window, { key: 'F8' });
    await settle();
    expect(open()).toEqual([false, false]);
  });

  it('closes a held mic when the window loses the keyboard, and leaves a latched one alone', async () => {
    render(<Keys />);
    fireEvent.keyDown(window, { key: 'F7' });
    await settle();
    fireEvent.blur(window);
    await settle();
    expect(open()).toEqual([false, false]);
    await press(screen.getByRole('button', { name: 'PL IFB' }), 80);
    fireEvent.blur(window);
    await settle();
    expect(open()).toEqual([false, true]);
  });

  it('closes a held mic when its key leaves the screen', async () => {
    const { unmount } = render(<TalkKey talk="private_line" />);
    fireEvent.pointerDown(screen.getByRole('button', { name: 'PL IFB' }), { button: 0 });
    await settle();
    expect(open()).toEqual([false, true]);
    unmount();
    await settle();
    expect(open()).toEqual([false, false]);
  });

  it('never lets a slow answer leave the mic open after the key was released', async () => {
    (window as unknown as { __TAURI_INTERNALS__: object }).__TAURI_INTERNALS__ = {};
    const calls: Array<{ active: boolean; answer: () => void }> = [];
    invokeMock.mockImplementation(
      (_cmd: string, args: { active: boolean }) =>
        new Promise((r) =>
          calls.push({
            active: args.active,
            answer: () => r({ ...clean, enabled: true, privateLineActive: args.active }),
          }),
        ),
    );
    render(<Keys />);
    await press(screen.getByRole('button', { name: 'PL IFB' }), HOLD_MS);
    expect(calls.map((c) => c.active)).toEqual([true]);
    calls[0].answer();
    await settle();
    expect(calls.map((c) => c.active)).toEqual([true, false]);
    calls[1].answer();
    await settle();
    expect(open()).toEqual([false, false]);
    expect(invokeMock.mock.calls[0]).toEqual(['set_talk', { key: 'private_line', active: true }]);
  });

  it('says why the mic did not open', async () => {
    (window as unknown as { __TAURI_INTERNALS__: object }).__TAURI_INTERNALS__ = {};
    invokeMock.mockRejectedValueOnce('PRIVATE LINE not opened: no talkback mic is chosen');
    render(<Keys />);
    await press(screen.getByRole('button', { name: 'PL IFB' }), 80);
    expect(told('TALKBACK')).toContain('no talkback mic is chosen');
    expect(open()).toEqual([false, false]);
    invokeMock.mockResolvedValue({ ...clean, enabled: true, privateLineActive: true });
    await press(screen.getByRole('button', { name: 'PL IFB' }), 80);
    expect(told('TALKBACK')).toBeUndefined();
  });
});

describe('Talkback mic input', () => {
  it('offers only inputs no track uses, and keeps tracks off it afterwards', async () => {
    render(<OutputMatrixPanel />);
    const pick = screen.getByRole('combobox', { name: 'Talkback Mic Input' });
    expect(pick).toHaveDisplayValue('NONE (SLATE = TONE)');
    expect(screen.getByRole('option', { name: /^IN 1 \(track 1/ })).toBeDisabled();
    fireEvent.change(pick, { target: { value: '30' } });
    await waitFor(() => expect(matrix().talkbackInput).toBe(30));

    render(<CrosspointMatrix />);
    fireEvent.click(screen.getByRole('tab', { name: '17–32' }));
    expect(screen.getByRole('button', { name: 'Route Input 31 to Track 1' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Route Input 30 to Track 1' })).toBeEnabled();
  });

  it('leaves the talkback input out of the 1:1 patch', () => {
    useOutputMatrixStore.setState({ matrix: { ...clean, talkbackInput: 3 } });
    render(<CrosspointMatrix />);
    fireEvent.click(screen.getByRole('button', { name: '1:1 STRAIGHT PATCH' }));
    fireEvent.click(screen.getByRole('button', { name: 'PATCH 1:1' }));
    const { tracks } = useTracksStore.getState();
    expect([tracks[2].inputSource, tracks[3].inputSource, tracks[4].inputSource]).toEqual([2, -1, 4]);
  });
});

describe('What is shown is what leaves the cart', () => {
  it('HW OUT and LTC OUT tell a timecode-only restart from everything on', () => {
    const show = (m: Partial<typeof clean>) =>
      act(() => useOutputMatrixStore.setState({ matrix: { ...clean, ...m } }));
    render(<HwOutKeys />);
    const names = () => screen.getAllByRole('button').map((b) => b.textContent);
    show({ enabled: false, ltcOnly: true, liveStreamActive: true, ltcOutEnabled: true });
    expect(names()).toEqual(['HW OUT: LTC ONLY — TURN ON', 'LTC OUT: ON']);
    show({ enabled: false, ltcOutEnabled: true });
    expect(names()).toEqual(['HW OUT: OFF — TURN ON', 'LTC OUT: NEEDS HW OUT']);
    show({ enabled: true, liveStreamActive: true, ltcOutEnabled: true });
    expect(names()).toEqual(['HW OUT: LIVE', 'LTC OUT: ON']);
  });

  it('bus levels follow the live frame, without adding the master fader again', () => {
    useOutputMatrixStore.setState({ matrix: { ...clean, enabled: true, masterMixDb: 6 } });
    const now = vi.spyOn(performance, 'now').mockReturnValue(1_000);
    render(<MasterBusSection />);
    render(<OutputMatrixPanel />);
    const at = (t: number, busPeaksDbfs: number[]) => {
      now.mockReturnValue(t);
      publishMeterFrame({ ...emptyFrame, peaksDbfs: silent(16).fill(-3), busPeaksDbfs });
    };
    at(2_000, [-96, -96, -18, -21, -30, -12, -96, -96]);
    const master = screen.getByLabelText('Master Mix and Headphone Monitor');
    expect(master).toHaveTextContent('-18/-21');
    expect(master).toHaveTextContent('-30 dB');
    expect(screen.getByText('MIX L (Master)').parentElement).toHaveTextContent('-18 dB');
    at(3_000, silent(8));
    expect(master).toHaveTextContent('-∞/-∞');
    expect(screen.getByText('MIX L (Master)').parentElement).toHaveTextContent('-∞ dB');
    now.mockRestore();
  });

  it('input lamps show the hardware inputs, not the tracks', () => {
    const now = vi.spyOn(performance, 'now').mockReturnValue(1_000);
    render(<CrosspointMatrix />);
    now.mockReturnValue(2_000);
    const inputPeaksDbfs = silent(16);
    inputPeaksDbfs[6] = -20;
    publishMeterFrame({ ...emptyFrame, peaksDbfs: silent(16).fill(-20, 0, 1), inputPeaksDbfs });
    const lamp = (n: number) => screen.getByTestId(`hw-input-led-${n}`).style.backgroundColor;
    expect(lamp(7)).toBe('var(--color-ok)');
    expect(lamp(1)).not.toBe('var(--color-ok)');
    now.mockRestore();
  });

  it('PRE/PST moves the IFB feed of one track', async () => {
    const track = useTracksStore.getState().tracks[4];
    render(<MixerFaderStrip track={track} />);
    const key = screen.getByRole('button', { name: `IFB feed of ${track.name} before the fader` });
    expect(key).toHaveTextContent('PST');
    fireEvent.click(key);
    await waitFor(() => expect(key).toHaveTextContent('PRE'));
    expect(matrix().trackSends.filter((s) => s.ifbPre).map((s) => s.index)).toEqual([4]);
  });

  it('the demo shows the same: POST follows the fader, buses are silent with HW OUT off', () => {
    const { tracks } = useTracksStore.getState();
    const armed = tracks.map((t) => ({ ...t, armed: true }));
    const down = { ...clean, trackSends: clean.trackSends.map((s) => ({ ...s, faderDb: -10, sendMix: true })) };
    const level = (f: MeterFrame) => Math.round(f.peaksDbfs[2]);
    expect(level(stepVirtualMeters(armed, true, false, down))).toBe(-20);
    const post = stepVirtualMeters(armed, true, false, down, 'POST_FADER');
    expect(level(post)).toBe(-30);
    expect(post.busPeaksDbfs).toEqual(silent(8));
    const live = stepVirtualMeters(armed, true, false, { ...down, enabled: true });
    expect(live.busPeaksDbfs?.[2]).toBe(-30);
  });
});
