/** Timecode, beat grid, pre-roll and fades of a song. */
import { act, fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { beatAt, isBeatOne, onBeat, preRollSecs, songTc } from '../components/playback/songGrid';
import { ShowPlaybackPanel } from '../components/playback/ShowPlaybackPanel';
import * as player from '../ipc/showPlayer';
import { useDiagnosticsStore } from '../stores/diagnosticsStore';
import { songCue } from '../stores/songDeck';
import { useSongTools } from '../stores/songTools';
import { songKey, useSongCuesStore } from '../stores/takeCuesStore';
import { useTransportStore } from '../stores/transportStore';

describe('sums', () => {
  const song = { bpm: 120, beatOffsetSec: 0.2 };
  it('finds beats, also before the first one', () => {
    expect(beatAt(song, 0.7)).toBeCloseTo(1);
    expect([-4, 0, 4].map(isBeatOne)).toEqual([true, true, true]);
    expect([-3, -1, 2].map(isBeatOne)).toEqual([false, false, false]);
    expect(onBeat(song, 1.1)).toBeCloseTo(1.2);
    expect(onBeat({ bpm: 60, beatOffsetSec: 0.9 }, 0.1)).toBeCloseTo(0.9);
    expect(onBeat({ bpm: null }, 1.1)).toBe(1.1);
    expect([preRollSecs('2bars', song), preRollSecs('off', song)]).toEqual([4, 0]);
  });
  it('counts timecode at every rate', () => {
    expect(songTc('01:00:00:00', 1, '24')).toBe('01:00:01:00');
    expect(songTc('00:00:59:28', 0.1, '29.97 DF')).toBe('00:01:00;02');
    expect(songTc('00:09:59;29', 0.04, '29.97 DF')).toBe('00:10:00;00');
    expect(songTc('00:00:00:00', -0.5, '25')).toBe('23:59:59:12');
    // An hour of video time is 3.6 s longer than one of the clock.
    expect(songTc('00:00:00:00', 3603.6, '23.976')).toBe('01:00:00:00');
    expect(songTc('', 1, '24')).toBeNull();
  });
});

const song = { id: 'c1', title: '01 — SONG', bpm: 120, beatOffsetSec: 0, ltcOffset: '01:00:00:00', durationSec: 60, peaks: [1], markers: [] };
const cue = () => useDiagnosticsStore.getState().showCues[0];
const play = vi.spyOn(player, 'playCue');
const stop = vi.spyOn(player, 'stopCue');

beforeEach(() => {
  vi.spyOn(player, 'cueHasAudio').mockReturnValue(true);
  play.mockReset().mockReturnValue(true);
  stop.mockReset();
  useTransportStore.setState({ fps: '25' });
  useSongTools.setState({ preRoll: 'off', snap: false });
  useSongCuesStore.setState({ points: {} });
  useDiagnosticsStore.setState({ showCues: [song], activeCueId: 'c1', showPositionSec: 10.1, showPlaying: false, abLoopEnabled: false, abLoopArmed: false });
  render(<ShowPlaybackPanel />);
});

const type = (label: string, value: string) => {
  const field = screen.getByLabelText(label);
  fireEvent.focus(field);
  fireEvent.change(field, { target: { value } });
  fireEvent.blur(field);
};

it('starts and stops with the fades and the timecode of the song', () => {
  type('FADE IN seconds', '1.5');
  type('FADE OUT seconds', '3');
  type('Timecode at the start of the song', '10000000');
  expect(cue()).toMatchObject({ fadeInSec: 1.5, fadeOutSec: 3, ltcOffset: '10:00:00:00' });
  expect(screen.getByLabelText('Timecode of the song')).toHaveTextContent('TC 10:00:10:02');
  fireEvent.click(screen.getByText('▶ PLAY CUE'));
  expect(play).toHaveBeenLastCalledWith('c1', 10.1, 100, null, { fadeInSec: 1.5, startTc: '10:00:00:00' });
  // Moved while it plays: at once.
  act(() => useDiagnosticsStore.getState().seekShow(20));
  expect(play).toHaveBeenLastCalledWith('c1', 20, 100, null, { fadeInSec: 0, startTc: '10:00:00:00' });
  fireEvent.click(screen.getByText('■ STOP CUE'));
  expect(stop).toHaveBeenLastCalledWith(3);
  act(() => useDiagnosticsStore.getState().panicCutShow());
  expect(stop).toHaveBeenLastCalledWith();
});

it('does not take a timecode that is none', () => {
  type('Timecode at the start of the song', '01:00:00:27');
  expect(cue().ltcOffset).toBe('01:00:00:00');
  expect(screen.getByRole('alert')).toHaveTextContent('NO SUCH TIMECODE');
});

it('begins earlier with a pre-roll, also before the song', () => {
  fireEvent.change(screen.getByLabelText('Pre-roll'), { target: { value: '2bars' } });
  fireEvent.click(screen.getByText('▶ PLAY CUE'));
  expect(play.mock.lastCall?.[1]).toBeCloseTo(6.1);
  act(() => useDiagnosticsStore.getState().playShowFrom(1));
  expect(play.mock.lastCall?.[1]).toBeCloseTo(-3);
  expect(JSON.parse(window.localStorage.getItem('resonate.songTools.v1') ?? '')).toEqual({ preRoll: '2bars', snap: false });
});

it('puts new points on the beat of the grid that was moved', () => {
  fireEvent.click(screen.getByText('BEAT 1 HERE'));
  expect(cue().beatOffsetSec).toBe(10.1);
  fireEvent.click(screen.getByLabelText('Beat grid later'));
  expect(cue().beatOffsetSec).toBe(10.11);
  fireEvent.click(screen.getByText('SNAP'));
  act(() => useDiagnosticsStore.setState({ showPositionSec: 12 }));
  act(() => songCue(3));
  expect(useSongCuesStore.getState().points[songKey(song)]).toEqual({ 3: 12.11 });
  act(() => useDiagnosticsStore.getState().stepAbLoop());
  expect(useDiagnosticsStore.getState().abLoopStartSec).toBeCloseTo(12.11);
});
