import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CrosspointMatrix } from '../components/patchbay/CrosspointMatrix';
import { SlateTrackPicker } from '../components/patchbay/SlateTrackPicker';
import * as sync from '../ipc/backendSync';
import * as commands from '../ipc/commands';
import { useOutputMatrixStore } from '../stores/outputMatrixStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

const mic = (talkbackInput: number | null) =>
  useOutputMatrixStore.setState((s) => ({ matrix: { ...s.matrix, talkbackInput } }));
const picker = () => screen.getByRole('combobox', { name: 'Slate Track' });

describe('slate track', () => {
  const before = useTracksStore.getState().tracks;
  beforeEach(() => {
    vi.spyOn(sync, 'refreshFromBackend').mockResolvedValue(undefined as never);
  });
  afterEach(() => {
    useTracksStore.setState({ tracks: before });
    mic(null);
    vi.restoreAllMocks();
  });

  it('is off, needs a talkback mic, and never offers the timecode track', async () => {
    const set = vi.spyOn(commands, 'cmdSetSlateTrack').mockResolvedValue(null);
    render(<SlateTrackPicker />);
    expect(picker()).toBeDisabled();
    expect(picker()).toHaveDisplayValue('NO TRACK');
    mic(20);
    await waitFor(() => expect(picker()).toBeEnabled());
    expect(screen.getAllByRole('option')).toHaveLength(before.filter((t) => !t.ltcChannel).length + 1);
    fireEvent.change(picker(), { target: { value: '9' } });
    await waitFor(() => expect(sync.refreshFromBackend).toHaveBeenCalled());
    expect(set).toHaveBeenCalledWith(9);
  });

  it('says why it was refused, and when the track is not armed', async () => {
    vi.spyOn(commands, 'cmdSetSlateTrack').mockRejectedValue('choose a talkback mic first');
    mic(20);
    useTracksStore.setState({
      tracks: before.map((t) => (t.index === 9 ? { ...t, slate: true, armed: false, inputSource: 20 } : t)),
    });
    render(<SlateTrackPicker />);
    expect(screen.getByRole('status')).toHaveTextContent('NOT ARMED');
    fireEvent.change(picker(), { target: { value: '8' } });
    await waitFor(() => {
      const told = useTransportStore.getState().banners.find((b) => b.code === 'SLATE_TRACK');
      expect(told?.message).toContain('choose a talkback mic first');
    });
  });

  it('goes on all tracks when asked, but not in the middle of a take', () => {
    const patch = vi.fn();
    useOutputMatrixStore.setState({ patchOptions: patch });
    render(<SlateTrackPicker />);
    const key = screen.getByRole('switch', { name: 'SLATE ON ALL TRACKS: OFF' });
    fireEvent.click(key);
    expect(patch).toHaveBeenCalledWith({ slateOnTracks: true });
    act(() => useTransportStore.setState({ transport: 'recording' }));
    expect(key).toBeDisabled();
    act(() => useTransportStore.setState({ transport: 'idle' }));
  });

  it('the patch shows the mic on its slate track', () => {
    mic(3);
    useTracksStore.setState({
      tracks: before.map((t) => (t.index === 9 ? { ...t, slate: true, name: 'SLATE', inputSource: 3 } : t)),
    });
    render(<CrosspointMatrix />);
    const cell = screen.getByRole('button', { name: 'Route Input 4 to Track 10' });
    expect(cell).toHaveAttribute('aria-pressed', 'true');
    expect(cell).toBeEnabled();
    expect(cell).toHaveAttribute('title', expect.stringContaining('SLATE'));
    expect(screen.getByRole('button', { name: 'Route Input 4 to Track 5' })).toBeDisabled();
  });
});
