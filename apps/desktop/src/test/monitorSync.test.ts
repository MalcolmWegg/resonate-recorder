/**
 * Every control that decides what is heard must reach the recorder, and show what the
 * recorder really does after a reload.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

import {
  flushBackendSync,
  initBackendSync,
  refreshFromBackend,
  resetBackendSyncForTests,
} from '../ipc/backendSync';
import { createInitialSnapshot } from '../ipc/seedData';
import { useMonitorStore } from '../stores/monitorStore';
import { useOutputMatrixStore } from '../stores/outputMatrixStore';
import { useTracksStore } from '../stores/tracksStore';

const sent = (cmd: string) => invokeMock.mock.calls.filter((c) => c[0] === cmd).map((c) => c[1]);

describe('What is heard', () => {
  const state = createInitialSnapshot();

  beforeEach(async () => {
    (window as unknown as { __TAURI_INTERNALS__: object }).__TAURI_INTERNALS__ = {};
    resetBackendSyncForTests();
    invokeMock.mockReset();
    const matrix = useOutputMatrixStore.getState().matrix;
    invokeMock.mockImplementation(async (cmd: string) =>
      cmd.startsWith('set_track_mix') || cmd.startsWith('set_output') ? matrix : state,
    );
    state.tracks[3] = { ...state.tracks[3], mute: true, gainDb: -6, hpfHz: 80, phaseInvert: true };
    state.monitor = { ...state.monitor, levelPct: 40, dim: true };
    await initBackendSync();
  });

  afterEach(() => {
    resetBackendSyncForTests();
    delete (window as unknown as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__;
  });

  it('shows the strip and headphone settings the recorder is using', () => {
    expect(useTracksStore.getState().tracks[3]).toMatchObject({
      mute: true,
      gainDb: -6,
      hpfHz: 80,
      phaseInvert: true,
    });
    expect(useMonitorStore.getState()).toMatchObject({ levelPct: 40, dim: true });
    expect(sent('set_monitor_state')).toEqual([]);
    expect(sent('set_meter_ballistics')).toHaveLength(1);
  });

  it('sends solo and PFL, one PFL at a time unless Shift is held', async () => {
    const { toggleSolo, togglePfl } = useTracksStore.getState();
    toggleSolo(2, 'EXCLUSIVE', false);
    togglePfl(4, 'EXCLUSIVE', false);
    togglePfl(5, 'EXCLUSIVE', false);
    togglePfl(6, 'EXCLUSIVE', true);
    await flushBackendSync();
    const last = sent('sync_tracks').at(-1) as { solo: boolean[]; pfl: boolean[] };
    expect(last.solo.flatMap((on, i) => (on ? [i] : []))).toEqual([2]);
    expect(last.pfl.flatMap((on, i) => (on ? [i] : []))).toEqual([5, 6]);
  });

  it('sends DIM, level, source and limiter', async () => {
    const m = useMonitorStore.getState();
    m.toggleDim();
    await flushBackendSync();
    m.setLevelPct(55);
    m.setSource('PLAYBACK');
    m.toggleMixLimiter();
    await flushBackendSync();
    const all = Object.assign({}, ...sent('set_monitor_state').map((c) => (c as { patch: object }).patch));
    expect(all).toEqual({ dim: false, levelPct: 55, source: 'PLAYBACK', mixLimiterEnabled: false });
  });

  it('keeps a change made while the recorder state was being read', async () => {
    let answer: (v: unknown) => void = () => undefined;
    invokeMock.mockImplementationOnce(() => new Promise((r) => (answer = r)));
    const reading = refreshFromBackend();
    useTracksStore.getState().setTrackGain(3, 5);
    state.tracks[3] = { ...state.tracks[3], gainDb: 5 };
    answer({ ...state, tracks: state.tracks.map((t) => ({ ...t, gainDb: 0 })) });
    await reading;
    expect(useTracksStore.getState().tracks[3].gainDb).toBe(5);
    await flushBackendSync();
    expect(useTracksStore.getState().tracks[3].gainDb).toBe(5);
  });

  it('sends a mute from the track list, for both halves of a linked pair', () => {
    useTracksStore.getState().toggleMute(8);
    expect(sent('set_track_mix_send')).toEqual([
      { patch: { index: 8, mute: true } },
      { patch: { index: 9, mute: true } },
    ]);
    useTracksStore.getState().toggleMute(8);
  });

  it('sends the automixer mode, and both SLATE buttons switch the same tone', () => {
    useTracksStore.getState().cycleDuganMode(4);
    expect(sent('set_track_dsp')).toEqual([{ patch: { index: 4, duganMode: 'AUTO' } }]);
    useMonitorStore.getState().toggleSlate();
    expect(sent('set_output_bus_options')).toEqual([{ patch: { slateActive: true } }]);
  });
});
