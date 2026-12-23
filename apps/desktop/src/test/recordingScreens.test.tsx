/** Folder change, waveform, ISO list and PRE key show what the recorder really has. */
import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

import { StorageTab } from '../components/settings/StorageTab';
import { TransportActions } from '../components/slate/TransportActions';
import { TakePlaybackBar } from '../components/takes/TakePlaybackBar';
import { TakeWaveformScrubber } from '../components/takes/TakeWaveformScrubber';
import { resetBackendSyncForTests } from '../ipc/backendSync';
import { createInitialSnapshot } from '../ipc/seedData';
import { useSlateStore } from '../stores/slateStore';
import { useTakesStore } from '../stores/takesStore';
import { useTransportStore } from '../stores/transportStore';

// Before the window counts as the desktop app: that starts without demo takes.
const seedTake = createInitialSnapshot().takes[0];
const settled = () => new Promise((r) => setTimeout(r, 20));

beforeEach(() => {
  (window as unknown as { __TAURI_INTERNALS__: object }).__TAURI_INTERNALS__ = {};
  resetBackendSyncForTests();
  useTransportStore.setState({ transport: 'idle', banners: [] });
  invokeMock.mockReset();
  invokeMock.mockImplementation(() => Promise.reject('no answer'));
});
afterEach(() => {
  delete (window as unknown as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__;
});

it('another recording folder brings its scene and take onto the slate', async () => {
  useSlateStore.setState({ scene: '12A', take: 4 });
  const paths = { primaryDir: '/ssd2', backupDir: null };
  invokeMock.mockImplementation(async (cmd: string) =>
    cmd === 'get_full_state'
      ? { ...createInitialSnapshot(), scene: '77', take: 9, takes: [], banners: [] }
      : cmd.endsWith('_storage_paths') ? paths : Promise.reject('not asked'),
  );
  render(<StorageTab />);
  await settled();
  fireEvent.click(screen.getByRole('button', { name: 'SAVE STORAGE PATHS' }));
  await settled();
  expect(useSlateStore.getState()).toMatchObject({ scene: '77', take: 9 });
});

it('draws no waveform it has not read', async () => {
  const { container } = render(
    <TakeWaveformScrubber takeId="tk-1" filePath="/x.wav" durationSecs={9} playheadSec={0} disabled={false} onSeek={() => undefined} />,
  );
  await settled();
  expect(container.querySelectorAll('span[style*="height"]')).toHaveLength(0);
});

it('offers every channel of a take from before the restart', () => {
  const take = { ...seedTake, id: 'tk-1', trackCount: 4, trackNames: [] };
  useTakesStore.setState({ takes: [take], playingTakeId: 'tk-1' });
  render(<TakePlaybackBar />);
  expect(screen.getByRole('option', { name: 'ISO: CH 3' })).toBeInTheDocument();
  useTakesStore.setState({ playingTakeId: null });
});

it('PRE cannot be changed while rolling, so it does not pretend to', () => {
  useTransportStore.setState({ transport: 'recording' });
  render(<TransportActions />);
  expect(screen.getByRole('button', { name: /^PRE/ })).toBeDisabled();
});
