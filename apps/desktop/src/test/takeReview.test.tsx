import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { PlaybackView } from '../components/playback/PlaybackView';
import { pieceAt, TranscriptWords } from '../components/playback/TranscriptWords';
import * as daemon from '../ipc/daemonClient';
import { createInitialSnapshot } from '../ipc/seedData';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useTakeReviewStore } from '../stores/takeReviewStore';
import { useTakesStore } from '../stores/takesStore';
import { useTransportStore } from '../stores/transportStore';

const word = (text: string, startSec: number) => ({ text, startSec, endSec: startSec + 0.2 });
const SEGMENTS = [
  { startSec: 2, endSec: 3, timecode: '', text: 'Hold the line.', confidence: 0.9, words: [word('Hold', 2), word('the', 2.4), word('line.', 2.6)] },
  { startSec: 9, endSec: 10, timecode: '', text: 'An older phrase', confidence: 0.9 },
];

describe('listening back to takes', () => {
  beforeEach(() => {
    const takes = createInitialSnapshot().takes;
    useTakeReviewStore.setState({ tab: 'takes', status: {}, engineReady: true });
    useTransportStore.setState({ transport: 'idle' });
    useTakesStore.setState({ takes, selectedTakeId: null, playingTakeId: null, playheadSec: 0, playbackSoloTrack: null });
    useIntelligenceStore.setState({
      transcripts: [{ takeId: takes[0].id, roll: 'S001', scene: '12A', take: 3, modelId: 'x', language: 'en', segments: SEGMENTS }],
    });
  });

  it('opens on the newest take and plays from the word that is clicked', () => {
    render(<PlaybackView />);
    const newest = useTakesStore.getState().takes[0];
    fireEvent.click(screen.getByRole('button', { name: 'line.' }));
    let s = useTakesStore.getState();
    expect(s.playingTakeId).toBe(newest.id);
    expect(s.playheadSec).toBeCloseTo(2.45);
    expect(screen.getByRole('button', { name: 'line.' })).toHaveAttribute('aria-current', 'true');
    // STOP keeps the place.
    fireEvent.click(screen.getByRole('button', { name: '■ STOP' }));
    s = useTakesStore.getState();
    expect(s.playingTakeId).toBeNull();
    expect(s.playheadSec).toBeCloseTo(2.45);
    fireEvent.click(screen.getByRole('button', { name: 'An older phrase' }));
    expect(useTakesStore.getState().playheadSec).toBeCloseTo(8.85);
  });

  it('starts another take from its beginning', () => {
    render(<PlaybackView />);
    fireEvent.click(screen.getByRole('button', { name: 'line.' }));
    const second = useTakesStore.getState().takes[1];
    fireEvent.click(screen.getAllByRole('button', { name: new RegExp(`${second.scene}_T0?${second.take}`) })[0]);
    const s = useTakesStore.getState();
    expect([s.playingTakeId, s.selectedTakeId, s.playheadSec]).toEqual([null, second.id, 0]);
    expect(screen.getByRole('button', { name: 'MAKE TRANSCRIPT' })).toBeInTheDocument();
  });

  it('forgets that speech recognition was missing once it is there', async () => {
    const failed = (takeId: string, message: string) => ({ takeId, state: 'failed' as const, message });
    useTakeReviewStore.setState({
      engineReady: false,
      status: { a: failed('a', 'no speech recognition is installed'), b: failed('b', 'the file is damaged') },
    });
    vi.spyOn(daemon, 'invokeBridge').mockResolvedValueOnce(true);
    await useTakeReviewStore.getState().refreshEngine();
    expect(Object.keys(useTakeReviewStore.getState().status)).toEqual(['b']);
  });

  it('never plays while recording', () => {
    useTransportStore.setState({ transport: 'recording' });
    render(<PlaybackView />);
    fireEvent.click(screen.getByRole('button', { name: 'line.' }));
    expect(useTakesStore.getState().playingTakeId).toBeNull();
    expect(screen.getByRole('button', { name: '▶ PLAY TAKE' })).toBeDisabled();
  });

  it('says why there is no transcript', async () => {
    useIntelligenceStore.setState({ transcripts: [] });
    const id = useTakesStore.getState().takes[0].id;
    useTakeReviewStore.setState({ refreshEngine: async () => undefined, engineReady: false });
    const { rerender } = render(<PlaybackView />);
    expect(screen.getByText(/not installed/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'INSTALL SPEECH RECOGNITION' })).toBeInTheDocument();
    useTakeReviewStore.setState({ engineReady: true, status: { [id]: { takeId: id, state: 'none', message: '' } } });
    rerender(<PlaybackView />);
    expect(await screen.findByText('No speech was heard in this take.')).toBeInTheDocument();
  });

  it('lights the word that is being said', () => {
    const p = [2, 2.4, 2.6].map((startSec) => ({ text: '', startSec }));
    expect([1.9, 2, 2.5, 99].map((t) => pieceAt(p, t))).toEqual([-1, 0, 1, 2]);
    const onJump = vi.fn();
    render(<TranscriptWords segments={SEGMENTS} playheadSec={2.3} playing disabled={false} onJump={onJump} />);
    expect(screen.getByRole('button', { name: 'the' })).toHaveAttribute('aria-current', 'true');
  });
});
