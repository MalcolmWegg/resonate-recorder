import { act, fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { PlaybackView } from '../components/playback/PlaybackView';
import { ShortcutsOverlayModal } from '../components/common/ShortcutsOverlayModal';
import { useHotkeys } from '../hooks/useHotkeys';
import { createInitialSnapshot } from '../ipc/seedData';
import * as player from '../ipc/showPlayer';
import { useDiagnosticsStore } from '../stores/diagnosticsStore';
import { useLayoutStore } from '../stores/layoutStore';
import { cueKey, useTakeCuesStore } from '../stores/takeCuesStore';
import { useTakeReviewStore } from '../stores/takeReviewStore';
import { useTakesStore } from '../stores/takesStore';
import { useTransportStore } from '../stores/transportStore';

function Screen() {
  useHotkeys();
  return (
    <>
      <PlaybackView />
      <ShortcutsOverlayModal />
    </>
  );
}
const digit = (n: number, more = {}) => fireEvent.keyDown(document.body, { key: String(n), code: `Digit${n}`, ...more });
const key = (k: string, more = {}) => fireEvent.keyDown(document.body, { key: k, code: k, ...more });
const deck = () => useTakesStore.getState();
const cue = (n: number) => ({ id: `c${n}`, title: `SONG ${n}`, bpm: null, ltcOffset: '', durationSec: 30, peaks: [], markers: [] });

beforeEach(() => {
  window.localStorage.clear();
  const takes = createInitialSnapshot().takes.map((t) => ({ ...t, durationSecs: 60 }));
  useTakeReviewStore.setState({ tab: 'takes' });
  useTransportStore.setState({ transport: 'idle' });
  useTakeCuesStore.setState({ points: {} });
  useLayoutStore.setState({ shortcutsOpen: false, guestLocked: false, activeView: 'playback' });
  useTakesStore.setState({ takes, selectedTakeId: null, playingTakeId: null, playheadSec: 0, playbackSoloTrack: null });
});

describe('cue points 1-9 in a take', () => {
  it('sets an empty number, plays a set one, clears with Shift, and keeps them', () => {
    render(<Screen />);
    const id = deck().takes[0].id;
    const own = cueKey(deck().takes[0]);
    useTakesStore.setState({ playheadSec: 12.345 });
    digit(3);
    expect(useTakeCuesStore.getState().points[own]).toEqual({ 3: 12.35 });
    expect(deck().playingTakeId).toBeNull();
    expect(JSON.parse(window.localStorage.getItem('resonate.takeCues.v1') ?? '')).toEqual({ [own]: { 3: 12.35 } });
    expect(document.querySelector('[data-cue="3"]')).not.toBeNull();

    useTakesStore.setState({ playheadSec: 40 });
    digit(3);
    expect([deck().playingTakeId, deck().playheadSec]).toEqual([id, 12.35]);
    digit(0);
    expect(deck().playingTakeId).toBeNull();
    fireEvent.keyDown(document.body, { key: '#', code: 'Digit3', shiftKey: true });
    expect(useTakeCuesStore.getState().points[own]).toBeUndefined();
  });

  it('belong to their own take, and can be cleared by touch', () => {
    render(<Screen />);
    const [a, b] = deck().takes;
    digit(1);
    key('ArrowDown');
    expect(deck().selectedTakeId).toBe(b.id);
    fireEvent.click(screen.getByRole('button', { name: 'Set cue 1 here' }));
    expect(Object.keys(useTakeCuesStore.getState().points).sort()).toEqual([cueKey(a), cueKey(b)].sort());
    fireEvent.click(screen.getByRole('button', { name: 'CLEAR CUE' }));
    fireEvent.click(screen.getByRole('button', { name: /^Clear cue 1/ }));
    expect(useTakeCuesStore.getState().points[cueKey(b)]).toBeUndefined();
  });

  it('do not turn up on a take of another show that has the same ID', () => {
    render(<Screen />);
    digit(1);
    expect(screen.getByRole('button', { name: /^Play from cue 1/ })).toBeInTheDocument();
    const [first, ...rest] = deck().takes;
    act(() => useTakesStore.setState({ takes: [{ ...first, tcStart: '09:30:00:00', durationSecs: 41 }, ...rest] }));
    expect(screen.getByRole('button', { name: 'Set cue 1 here' })).toBeInTheDocument();
    // A corrected slate is still the same take.
    act(() => useTakesStore.setState({ takes: [{ ...first, scene: '99Z', filename: '99Z_T01.WAV' }, ...rest] }));
    expect(screen.getByRole('button', { name: /^Play from cue 1/ })).toBeInTheDocument();
  });

  it('moves and plays with K, J, L and the arrows, never past the ends', () => {
    render(<Screen />);
    key('l');
    key('ArrowRight');
    expect(deck().playheadSec).toBe(6);
    key('j');
    key('j');
    expect(deck().playheadSec).toBe(0);
    key('k');
    expect(deck().playingTakeId).not.toBeNull();
    key('k');
    expect(deck().playingTakeId).toBeNull();
  });

  it('does nothing while recording, while typing, or behind a window', () => {
    render(<Screen />);
    useTransportStore.setState({ transport: 'recording' });
    digit(1);
    key('k');
    key('l');
    expect([useTakeCuesStore.getState().points, deck().playingTakeId, deck().playheadSec]).toEqual([{}, null, 0]);
    useTransportStore.setState({ transport: 'idle' });
    const field = document.body.appendChild(document.createElement('input'));
    fireEvent.keyDown(field, { key: '1', code: 'Digit1' });
    field.remove();
    fireEvent.keyDown(document.body, { key: '?' });
    digit(1);
    expect(useTakeCuesStore.getState().points).toEqual({});
  });
});

describe('show cues on 1-9', () => {
  it('plays that cue from its beginning, also while recording', () => {
    vi.spyOn(player, 'cueHasAudio').mockReturnValue(true);
    const play = vi.spyOn(player, 'playCue').mockReturnValue(true);
    useTakeReviewStore.setState({ tab: 'cues' });
    useDiagnosticsStore.setState({ showCues: [cue(1), cue(2)], activeCueId: 'c1', showPositionSec: 9 });
    render(<Screen />);
    useTransportStore.setState({ transport: 'recording' });
    digit(2);
    expect(play).toHaveBeenLastCalledWith('c2', 0, expect.anything(), null);
    expect(useDiagnosticsStore.getState().showPlaying).toBe(true);
    digit(2, { repeat: true });
    digit(7);
    expect(play).toHaveBeenCalledTimes(1);
    digit(0);
    expect(useDiagnosticsStore.getState().showPlaying).toBe(false);
    expect(useTransportStore.getState().transport).toBe('recording');
  });
});

describe('more keys everywhere', () => {
  it('opens each screen with Ctrl and its number, without touching the cues', () => {
    render(<Screen />);
    digit(2, { ctrlKey: true });
    expect(useLayoutStore.getState().activeView).toBe('mixer');
    expect(useTakeCuesStore.getState().points).toEqual({});
    digit(3, { ctrlKey: true, altKey: true });
    expect(useLayoutStore.getState().activeView).toBe('mixer');
  });

  it('circles the last take and shows the take list', () => {
    render(<Screen />);
    const was = deck().takes[0].circled;
    key('C', { ctrlKey: true, shiftKey: true });
    expect(deck().takes[0].circled).toBe(!was);
    const open = useLayoutStore.getState().takeBrowserOpen;
    key('b', { ctrlKey: true });
    expect(useLayoutStore.getState().takeBrowserOpen).toBe(!open);
  });
});
