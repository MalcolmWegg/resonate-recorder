/**
 * Click and thumper must stay with the cue: at another speed, and on every screen.
 */
import { act, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const cue = vi.hoisted(() => ({ from: 0, speed: 0.8 }));
vi.mock('../ipc/showPlayer', async (original) => ({
  ...(await original<object>()),
  cuePositionSec: () => ((Date.now() - cue.from) / 1000) * cue.speed,
}));
vi.mock('../ipc/playbackAudioEngine', async (original) => ({
  ...(await original<object>()),
  playClickPulse: vi.fn(),
  playThumperPulse: vi.fn(),
}));

import { App } from '../App';
import { playClickPulse } from '../ipc/playbackAudioEngine';
import { useDiagnosticsStore } from '../stores/diagnosticsStore';
import { useLayoutStore } from '../stores/layoutStore';

beforeEach(() => {
  vi.useFakeTimers();
  cue.from = Date.now();
  useDiagnosticsStore.setState({
    showCues: [
      { id: 'c1', title: 'SONG', bpm: 120, ltcOffset: '00:00:00:00', durationSec: 60, peaks: [], markers: [] },
    ],
    activeCueId: 'c1',
    showPlaying: true,
    countInPa: true,
    showVarispeedPct: 80,
  });
  useLayoutStore.setState({ activeView: 'playback' });
});
afterEach(() => {
  useDiagnosticsStore.setState({ showCues: [], activeCueId: '', showPlaying: false, showVarispeedPct: 100 });
  useLayoutStore.setState({ activeView: 'cart' });
  vi.useRealTimers();
});

it('clicks with the slowed cue, and goes on when another screen is opened', async () => {
  render(<App />);
  expect(screen.queryByText(/EARWIG IFB|THUMPER SUB/)).not.toBeInTheDocument();
  const clicks = () => vi.mocked(playClickPulse).mock.calls.length;
  // 5 s at 80 % is 4 s of music: 8 beats at 120 BPM, give or take the one on the edge.
  await act(() => vi.advanceTimersByTimeAsync(5_000));
  expect(Math.abs(clicks() - 8)).toBeLessThanOrEqual(1);
  act(() => useLayoutStore.setState({ activeView: 'cart' }));
  await act(() => vi.advanceTimersByTimeAsync(5_000));
  expect(Math.abs(clicks() - 16)).toBeLessThanOrEqual(1);
}, 30_000);
