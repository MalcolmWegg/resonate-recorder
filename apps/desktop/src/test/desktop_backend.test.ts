/**
 * Desktop-mode (Tauri) behaviour: the UI must reflect the recorder backend, never run ahead
 * of it. `@tauri-apps/api/core` is mocked so each test controls what the backend answers.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

import { createInitialSnapshot } from '../ipc/seedData';
import type { FullStateSnapshot, MeterFrame } from '../ipc/types';
import {
  flushBackendSync,
  handleMeterFrame,
  initBackendSync,
  resetBackendSyncForTests,
} from '../ipc/backendSync';
import { markFalseTakeAction, startRecordingAction, stopRecordingAction } from '../stores/actions';
import { useSlateStore } from '../stores/slateStore';
import { useTakesStore } from '../stores/takesStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

function backendState(over: Partial<FullStateSnapshot> = {}): FullStateSnapshot {
  const seed = createInitialSnapshot();
  return {
    ...seed,
    project: 'SHOW',
    roll: 'A001',
    scene: '7',
    take: 3,
    notes: '',
    transport: 'idle',
    tcSource: 'TOD (system clock)',
    tcLocked: false,
    takes: [],
    banners: [],
    ...over,
  } as FullStateSnapshot;
}

function frame(over: Partial<MeterFrame> = {}): MeterFrame {
  return {
    timecode: '10:00:00:00',
    framesRecorded: 0,
    peaksDbfs: [],
    rmsDbfs: [],
    peakHoldDbfs: [],
    clipped: [],
    duganGrDb: [],
    spectrumBins: [],
    dpcPeakUs: 0,
    dpcP99Us: 0,
    dpcSeverity: 'GREEN',
    tcSource: 'TOD (system clock)',
    tcLocked: false,
    banners: [],
    stateRev: 0,
    ...over,
  };
}

let state: FullStateSnapshot;

beforeEach(async () => {
  (window as unknown as { __TAURI_INTERNALS__: object }).__TAURI_INTERNALS__ = {};
  resetBackendSyncForTests();
  useTransportStore.setState({ transport: 'idle', banners: [] });
  state = backendState();
  invokeMock.mockReset();
  invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === 'get_full_state') return state;
    return state;
  });
  await initBackendSync();
  invokeMock.mockClear();
});

afterEach(() => {
  resetBackendSyncForTests();
  delete (window as unknown as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__;
});

describe('desktop backend is the source of truth', () => {
  it('hydrates slate and an empty take log from the backend (no demo takes)', () => {
    const slate = useSlateStore.getState();
    expect([slate.roll, slate.scene, slate.take]).toEqual(['A001', '7', 3]);
    expect(useTakesStore.getState().takes).toEqual([]);
  });

  it('stays IDLE and raises a CRITICAL banner when the backend refuses to record', async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'start_record') throw 'No tracks armed — arm at least one track before recording';
      return state;
    });
    const ok = await startRecordingAction();
    expect(ok).toBe(false);
    expect(useTransportStore.getState().transport).toBe('idle');
    const banner = useTransportStore.getState().banners.find((b) => b.code === 'REC_START');
    expect(banner?.severity).toBe('CRITICAL');
    expect(banner?.message).toContain('NOT RECORDING');
  });

  it('only shows RECORDING once the backend confirms', async () => {
    let release: (v: FullStateSnapshot) => void = () => undefined;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'start_record') {
        return new Promise<FullStateSnapshot>((r) => {
          release = r;
        });
      }
      return Promise.resolve(state);
    });
    const pending = startRecordingAction();
    await vi.waitFor(() =>
      expect(invokeMock.mock.calls.some((c) => c[0] === 'start_record')).toBe(true),
    );
    // Backend has not answered yet: the UI must not claim to be recording.
    expect(useTransportStore.getState().transport).toBe('idle');
    release(backendState({ transport: 'recording' }));
    await pending;
    expect(useTransportStore.getState().transport).toBe('recording');
  });

  it('logs the take from the backend on stop (verified flag comes from disk)', async () => {
    useTransportStore.setState({ transport: 'recording' });
    const take = {
      ...createInitialSnapshot().takes[0],
      id: 'tk-0001',
      scene: '7',
      take: 3,
      verified: false,
      notes: 'AUDIO DROPOUT in this take',
    };
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'stop_record') return backendState({ take: 4, takes: [take] });
      return state;
    });
    expect(await stopRecordingAction()).toBe(true);
    expect(useTransportStore.getState().transport).toBe('idle');
    expect(useTakesStore.getState().takes).toEqual([take]);
    expect(useSlateStore.getState().take).toBe(4);
  });

  it('false take is decided by the backend, not decremented twice locally', async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'mark_false_take') return backendState({ take: 3 });
      return state;
    });
    useSlateStore.setState({ take: 4 });
    await flushBackendSync();
    await markFalseTakeAction();
    expect(useSlateStore.getState().take).toBe(3);
  });

  it('pushes slate edits and track arms to the backend before recording', async () => {
    useSlateStore.getState().setScene('42B');
    useTracksStore.getState().setTrackArmed(0, false, false);
    await flushBackendSync();
    const cmds = invokeMock.mock.calls.map((c) => c[0]);
    expect(cmds).toContain('set_slate');
    expect(cmds).toContain('sync_tracks');
    const slateCall = invokeMock.mock.calls.find((c) => c[0] === 'set_slate');
    expect(slateCall?.[1]).toEqual({ scene: '42B' });
    const armCall = invokeMock.mock.calls.find((c) => c[0] === 'sync_tracks');
    expect((armCall?.[1] as { armed: boolean[] }).armed[0]).toBe(false);
  });

  it('a loaded name template reaches the recorder, which writes the names into the files', async () => {
    useTracksStore.setState((s) => ({ tracks: s.tracks.map((t) => ({ ...t, name: `CH ${t.index + 1}` })) }));
    useTracksStore.getState().applyTemplate('Standard 8ch Narrative');
    await flushBackendSync();
    const sent = invokeMock.mock.calls.filter((c) => c[0] === 'set_track_name').map((c) => c[1]);
    expect(sent).toHaveLength(8);
    expect(sent).toContainEqual({ index: 4, name: 'LAV 1' });
  });

  it('a take that cannot be played is not shown as playing', async () => {
    const take = { ...createInitialSnapshot().takes[0], filePath: 'E:/gone.wav' };
    useTakesStore.setState({ takes: [take], playingTakeId: null });
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'play_take') throw 'The file is not there';
      return state;
    });
    useTakesStore.getState().startTakePlayback(take.id, false);
    await vi.waitFor(() =>
      expect(useTakesStore.getState().playbackStatus).toContain('The file is not there'),
    );
    expect(useTakesStore.getState().playingTakeId).toBeNull();
  });

  it('tells the recorder to keep the tone on when REC starts', async () => {
    useTransportStore.setState({ holdToneOnRec: false });
    useTransportStore.getState().toggleHoldToneOnRec();
    await vi.waitFor(() =>
      expect(invokeMock.mock.calls).toContainEqual(['set_monitor_state', { patch: { holdToneOnRec: true } }]),
    );
  });

  it('applies backend health banners, TC source and re-reads state on stateRev change', async () => {
    handleMeterFrame(
      frame({
        tcSource: 'LTC IN 16',
        tcLocked: true,
        banners: [{ id: 'b-DROPOUT', severity: 'CRITICAL', code: 'DROPOUT', message: 'AUDIO DROPOUT' }],
        stateRev: 5,
      }),
    );
    expect(useTransportStore.getState().tcSource).toBe('LTC IN 16');
    expect(useTransportStore.getState().tcLocked).toBe(true);
    expect(useTransportStore.getState().banners.some((b) => b.code === 'DROPOUT')).toBe(true);
    await flushBackendSync();
    expect(invokeMock.mock.calls.some((c) => c[0] === 'get_full_state')).toBe(true);
    // Banner disappears when the backend clears it.
    handleMeterFrame(frame({ banners: [], stateRev: 5 }));
    expect(useTransportStore.getState().banners.some((b) => b.code === 'DROPOUT')).toBe(false);
  });
});
