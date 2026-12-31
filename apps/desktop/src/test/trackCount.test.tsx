import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { TrackCountRow } from '../components/settings/TrackCountRow';
import { TrackTable } from '../components/meters/TrackTable';
import * as commands from '../ipc/commands';
import { createInitialSnapshot } from '../ipc/virtualSim';
import type { FullStateSnapshot } from '../ipc/types';
import { useLayoutStore } from '../stores/layoutStore';
import { useTracksStore } from '../stores/tracksStore';

const first = useTracksStore.getState();

function recorderWith(count: number): FullStateSnapshot {
  const snap = createInitialSnapshot();
  const one = snap.tracks[2];
  const more = Array.from({ length: count }, (_, i) => ({ ...one, index: i, number: i + 1, name: `TRACK ${i + 1}`, inputSource: i }));
  return { ...snap, tracks: [...snap.tracks.slice(0, 16), ...more.slice(16)].slice(0, count) };
}

beforeEach(() => useTracksStore.setState(first, true));
afterEach(() => vi.restoreAllMocks());

it('shows all 64 tracks of the recorder, and 16 again only after asking', async () => {
  const set = vi.spyOn(commands, 'cmdSetTrackCount').mockImplementation(async (n) => recorderWith(n));
  render(<TrackCountRow locked={false} onError={() => undefined} />);
  fireEvent.change(screen.getByLabelText('TRACKS'), { target: { value: '64' } });
  await waitFor(() => expect(useTracksStore.getState().tracks).toHaveLength(64));
  const { tracks, displayOrder } = useTracksStore.getState();
  expect(tracks[63]).toMatchObject({ index: 63, name: 'TRACK 64', inputSource: 63 });
  expect(displayOrder).toHaveLength(64);

  fireEvent.change(screen.getByLabelText('TRACKS'), { target: { value: '16' } });
  expect(set).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole('button', { name: 'KEEP 16' }));
  await waitFor(() => expect(useTracksStore.getState().tracks).toHaveLength(16));
});

it('says why the recorder refused', async () => {
  vi.spyOn(commands, 'cmdSetTimecodeTrack').mockRejectedValue('Track 16 records SLATE');
  const onError = vi.fn();
  render(<TrackCountRow locked={false} onError={onError} />);
  fireEvent.click(screen.getByRole('checkbox'));
  await waitFor(() => expect(onError).toHaveBeenCalledWith('Tracks not changed: Track 16 records SLATE'));
});

it('has all 64 standing meters on one screen, and the number arms', () => {
  useTracksStore.getState().keepTracks(recorderWith(64).tracks);
  useLayoutStore.setState({ meterOrientation: 'vertical' });
  render(<TrackTable />);
  const wall = screen.getByLabelText('All Meters');
  expect(wall.querySelectorAll('canvas')).toHaveLength(64);
  const before = useTracksStore.getState().tracks[63].armed;
  fireEvent.click(screen.getByRole('button', { name: 'Arm track 64' }));
  expect(useTracksStore.getState().tracks[63].armed).toBe(!before);
  useLayoutStore.setState({ meterOrientation: 'horizontal' });
});
