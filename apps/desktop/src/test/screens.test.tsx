/**
 * Desktop mode: every control must reach the recorder, show what the recorder answered, and
 * never show something that was made up. `@tauri-apps/api/core` is mocked.
 */
import { createEvent, act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

import { RecStatusBanner } from '../components/hero/RecStatusBanner';
import { TrackTable } from '../components/meters/TrackTable';
import { SoundReportModal } from '../components/reports/SoundReportModal';
import { AlwaysRecordCard } from '../components/settings/AlwaysRecordCard';
import { StorageTab } from '../components/settings/StorageTab';
import { TransportActions } from '../components/slate/TransportActions';
import { TakePlaybackBar } from '../components/takes/TakePlaybackBar';
import { useHotkeys } from '../hooks/useHotkeys';
import { useMeterLoop } from '../hooks/useMeterLoop';
import { applyBackendBanners } from '../ipc/backendBanners';
import { resetBackendSyncForTests } from '../ipc/backendSync';
import { createInitialSnapshot } from '../ipc/seedData';
import type { FullStateSnapshot, StatusBanner } from '../ipc/types';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useLayoutStore } from '../stores/layoutStore';
import { useSlateStore } from '../stores/slateStore';
import { useTakesStore } from '../stores/takesStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

const win = window as unknown as { __TAURI_INTERNALS__?: object };
const seed = createInitialSnapshot();
const state = {
  ...seed, project: 'SHOW', roll: 'A001', scene: '7', take: 3, notes: '',
  transport: 'idle', takes: [], banners: [],
} as FullStateSnapshot;
const calls = (cmd: string) => invokeMock.mock.calls.filter(([c]) => c === cmd);
const told = (code: string) =>
  useTransportStore.getState().banners.find((b) => b.code === code)?.message;
/** Answer some commands; the rest gets the full state. A function may throw a refusal. */
const answer = (by: Record<string, () => unknown>) =>
  invokeMock.mockImplementation(async (cmd: string) => (by[cmd] ? by[cmd]() : state));
const refuse = (why: string) => () => {
  throw why;
};
const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));

beforeEach(() => {
  win.__TAURI_INTERNALS__ = {};
  resetBackendSyncForTests();
  localStorage.clear();
  invokeMock.mockReset();
  answer({});
  useTransportStore.setState({ transport: 'idle', banners: [] });
  useSlateStore.setState({ roll: 'A001', scene: '7', take: 3 });
  useTracksStore.setState({ tracks: seed.tracks });
  useTakesStore.setState({ takes: seed.takes, playingTakeId: null, playheadSec: 0, playbackStatus: null });
});

afterEach(() => {
  resetBackendSyncForTests();
  delete win.__TAURI_INTERNALS__;
});

describe('hotkeys', () => {
  function Keys() {
    useHotkeys();
    return <input type="range" aria-label="fader" />;
  }

  it.each([{ code: 'Space', key: ' ' }, { code: 'F9', key: 'F9' }])(
    'S-09: holding $code rolls once and does not stop again',
    async (key) => {
      answer({ start_record: () => ({ ...state, transport: 'recording' }) });
      render(<Keys />);
      fireEvent.keyDown(document.body, key);
      await waitFor(() => expect(useTransportStore.getState().transport).toBe('recording'));
      fireEvent.keyDown(document.body, { ...key, repeat: true });
      await settle();
      expect(calls('stop_record')).toHaveLength(0);
    },
  );

  it('a take needs a double tap of Space to stop, and the screen says so after one', async () => {
    answer({ stop_record: () => ({ ...state, transport: 'idle' }) });
    useTransportStore.setState({ transport: 'recording' });
    render(<><Keys /><RecStatusBanner /></>);
    const tap = (at: number) => {
      const e = createEvent.keyDown(document.body, { code: 'Space', key: ' ' });
      Object.defineProperty(e, 'timeStamp', { value: at });
      fireEvent(document.body, e);
    };
    tap(1000);
    expect(screen.getByRole('status')).toHaveTextContent('TAP SPACE TWICE QUICKLY TO STOP');
    tap(5000);
    tap(5601);
    await settle();
    expect(calls('stop_record')).toHaveLength(0);
    tap(6100);
    await waitFor(() => expect(calls('stop_record')).toHaveLength(1));
  });

  it('S-23: Space rolls after a fader was used', async () => {
    render(<Keys />);
    fireEvent.keyDown(screen.getByLabelText('fader'), { code: 'Space', key: ' ' });
    await waitFor(() => expect(calls('start_record')).toHaveLength(1));
  });
});

describe('take list', () => {
  it('S-03: a refused edit is reported and the take shows as it is', async () => {
    const take = { ...seed.takes[0], circled: false };
    useTakesStore.setState({ takes: [take] });
    answer({
      retag_take_metadata: refuse('STOP first'),
      get_full_state: () => ({ ...state, takes: [take] }),
    });
    useTakesStore.getState().toggleCircle(take.id);
    await waitFor(() => expect(told('TAKE_EDIT')).toContain('STOP first'));
    await waitFor(() => expect(useTakesStore.getState().takes[0].circled).toBe(false));
  });

  it('S-17: a take that cannot be read has no waveform and does not look like playing', async () => {
    const take = { ...seed.takes[0], filePath: '/gone/12A_T03.WAV' };
    useTakesStore.setState({ takes: [take] });
    answer({ read_take_waveform: refuse('gone'), play_take: refuse('gone') });
    render(<TakePlaybackBar />);
    await settle();
    const bars = [...screen.getByLabelText('Take Waveform Scrubber').querySelectorAll('span')]
      .filter((s) => !s.hasAttribute('aria-hidden'))
      .map((s) => s.style.height);
    expect(new Set(bars).size).toBeLessThanOrEqual(1);
    fireEvent.click(screen.getByRole('button', { name: /REVIEW TAKE/ }));
    await screen.findByText(/Playback error: gone/);
    expect(useTakesStore.getState().playingTakeId).toBeNull();
  });

  it('S-16: the playhead moves at the speed of the sound', async () => {
    delete win.__TAURI_INTERNALS__;
    vi.useFakeTimers();
    try {
      function Review() {
        useMeterLoop();
        return <TakePlaybackBar />;
      }
      const take = { ...seed.takes[0], filePath: undefined, durationSecs: 10 };
      useTakesStore.setState({ takes: [take] });
      render(<Review />);
      act(() => void useTakesStore.getState().startTakePlayback(take.id, false));
      await act(() => vi.advanceTimersByTimeAsync(1000));
      expect(useTakesStore.getState().playheadSec).toBeCloseTo(1, 1); // was 2.0
    } finally {
      vi.useRealTimers();
    }
  });

  it('S-01: the report of a closed roll can be saved', async () => {
    const [a, b] = seed.takes;
    useTakesStore.setState({ takes: [{ ...a, roll: 'A001' }, { ...b, roll: 'S000' }] });
    useLayoutStore.setState({ reportModalOpen: true });
    answer({ export_report: () => ({ format: 'PDF', filename: '/a/S000/x.pdf', byteLen: 9, preview: '' }) });
    render(<SoundReportModal />);
    fireEvent.change(screen.getByLabelText('Report Roll'), { target: { value: 'S000' } });
    fireEvent.click(screen.getByRole('button', { name: /GENERATE & SAVE/ }));
    await screen.findByText(/SAVED: \/a\/S000\/x\.pdf/);
    expect(calls('export_report')[0][1]).toEqual({ format: 'pdf', roll: 'S000' });
    useLayoutStore.setState({ reportModalOpen: false });
  });
});

describe('Always-Record card', () => {
  const off = { enabled: false, targetDir: '', maxGb: 25, trackMode: 'mix_only', customTrackIndices: [0, 1] };
  const idle = {
    active: false, targetDir: '', usedGb: 0, maxGb: 25, segmentCount: 0,
    pausedLowSpace: false, statusMessage: 'Always-Record OFF',
  };
  const running = { ...idle, active: true, targetDir: '/tape' };

  it('S-05: shows OFF when the recorder is off, whatever the browser remembers', async () => {
    localStorage.setItem('resonate.alwaysrec.v1', JSON.stringify({ ...off, enabled: true, targetDir: '/tape' }));
    answer({ get_always_record_config: () => off, get_always_record_status: () => idle });
    render(<AlwaysRecordCard />);
    await settle();
    expect(screen.getByRole('button', { name: 'ALWAYS-REC OFF' })).toBeInTheDocument();
  });

  it('S-05: a refusal is not shown as ARMED', async () => {
    answer({
      get_always_record_config: () => ({ ...off, enabled: true, targetDir: '/tape' }),
      get_always_record_status: () => idle,
      set_always_record_config: refuse('create _AlwaysRecord dir: denied'),
    });
    render(<AlwaysRecordCard />);
    fireEvent.click(await screen.findByRole('button', { name: 'ALL ARMED TRACKS' }));
    await screen.findByText(/denied/);
    expect(screen.queryByText(/ARMED \(/)).toBeNull();
    expect(screen.queryByRole('button', { name: /ALWAYS-REC ON/ })).toBeNull();
  });

  it('S-06: a half-typed space cap is not used (it would delete the tape)', async () => {
    answer({
      get_always_record_config: () => ({ ...off, enabled: true, targetDir: '/tape' }),
      get_always_record_status: () => running,
      set_always_record_config: () => running,
    });
    render(<AlwaysRecordCard />);
    await settle();
    const cap = screen.getByLabelText('Always-Record Space Cap GB');
    fireEvent.change(cap, { target: { value: '1' } });
    fireEvent.change(cap, { target: { value: '100' } });
    await settle();
    expect(calls('set_always_record_config')).toHaveLength(0);
    fireEvent.blur(cap);
    await waitFor(() => expect(calls('set_always_record_config')).toHaveLength(1));
    expect(calls('set_always_record_config')[0][1]).toMatchObject({ config: { maxGb: 100 } });
  });
});

describe('other controls', () => {
  it('S-08: the time machine does not invent a take', async () => {
    answer({ rescue_missed_take: refuse('No live input is buffered') });
    const before = useTakesStore.getState().takes.length;
    useIntelligenceStore.getState().saveTimeMachineRehearsal(false);
    await waitFor(() => expect(told('TIME_MACHINE')).toContain('No live input'));
    expect(useTakesStore.getState().takes).toHaveLength(before);
    expect(useSlateStore.getState().take).toBe(3);
    expect(useIntelligenceStore.getState().timeMachine.lastSavedMessage).toBe('NOT SAVED');
  });

  it('S-10: the slate of another recording folder shows at once', async () => {
    answer({
      get_storage_paths: () => ({ primaryDir: '/a', backupDir: null }),
      set_storage_paths: () => ({ primaryDir: '/b', backupDir: null }),
      get_full_state: () => ({ ...state, scene: '44', take: 9, fps: '25' }),
    });
    render(<StorageTab />);
    await screen.findByDisplayValue('/a');
    fireEvent.click(screen.getByRole('button', { name: 'SAVE STORAGE PATHS' }));
    await waitFor(() => expect(useSlateStore.getState().scene).toBe('44'));
    expect([useSlateStore.getState().take, useTransportStore.getState().fps]).toEqual([9, '25']);
  });

  it('S-12: a track template reaches the recorder and leaves the LTC track alone', () => {
    const s = useTracksStore.getState();
    const names = s.tracks.map((_, i) => `NEW ${i}`);
    useTracksStore.setState({ templates: [{ name: 'T', trackNames: names }] });
    useTracksStore.getState().applyTemplate('T');
    const wanted = s.tracks.filter((t) => !t.ltcChannel).map((t) => ({ index: t.index, name: `NEW ${t.index}` }));
    expect(calls('set_track_name').map(([, a]) => a)).toEqual(wanted);
  });

  it('S-14: the right mouse button does not arm or disarm', () => {
    render(<TrackTable />);
    const track = useTracksStore.getState().tracks[2];
    const key = screen.getByRole('button', { name: `Arm Track ${track.number}` });
    fireEvent.mouseDown(key, { button: 2 });
    fireEvent.contextMenu(key);
    expect(useTracksStore.getState().tracks[2].armed).toBe(track.armed);
  });

  it('S-19: PRE does not change while a take rolls', () => {
    useTransportStore.setState({ transport: 'recording', preRollSecs: 5, preRollEnabled: true });
    render(<TransportActions />);
    fireEvent.click(screen.getByRole('button', { name: 'PRE 5s' }));
    useTransportStore.getState().togglePreRoll();
    const { preRollSecs, preRollEnabled } = useTransportStore.getState();
    expect([preRollSecs, preRollEnabled]).toEqual([5, true]);
  });

  it('S-24: a dismissed alert stays away until it says something new', () => {
    const alert: StatusBanner = { id: 'b', severity: 'CRITICAL', code: 'DROPOUT', message: '20 ms lost' };
    const raise = (b: StatusBanner[]) => act(() => applyBackendBanners(b));
    render(<RecStatusBanner />);
    raise([alert]);
    fireEvent.click(screen.getByRole('button', { name: 'DISMISS' }));
    raise([alert]);
    expect(screen.queryByText('20 ms lost')).toBeNull();
    raise([{ ...alert, message: '90 ms lost' }]);
    expect(screen.getByText('90 ms lost')).toBeInTheDocument();
    raise([]);
    raise([alert]);
    expect(screen.getByText('20 ms lost')).toBeInTheDocument();
  });
});
