/** Snapshots ask before they change anything, keep what is safe, and can be undone. */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

import { SnapshotsCard } from '../components/settings/SnapshotsCard';
import { resetBackendSyncForTests } from '../ipc/backendSync';
import { useSnapshotsStore } from '../stores/snapshotsStore';
import { useTransportStore } from '../stores/transportStore';

const cart = { tracks: [{ name: 'ANNA', armed: true, inputSource: 4 }], sends: [] };
const before = { tracks: [{ name: 'BEN', armed: true, inputSource: 0 }], sends: [] };
const NONE = { names: false, inputs: false, sound: false, tracks: [] };
const key = (name: string) => screen.getByRole('button', { name });
const calls = () => invokeMock.mock.calls.filter(([c]) => c === 'recall_snapshot').map(([, a]) => a);

beforeEach(() => {
  (window as unknown as { __TAURI_INTERNALS__: object }).__TAURI_INTERNALS__ = {};
  resetBackendSyncForTests();
  useTransportStore.setState({ transport: 'idle' });
  useSnapshotsStore.setState({ list: [], safe: NONE, undo: null, said: null });
  invokeMock.mockReset();
  invokeMock.mockImplementation(async (c: string) =>
    c === 'get_snapshot' ? cart : c === 'recall_snapshot' ? { before, left: [] } : Promise.reject('not asked'),
  );
});
afterEach(() => {
  delete (window as unknown as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__;
});

const saveCastA = async () => {
  fireEvent.change(screen.getByLabelText('Snapshot name'), { target: { value: 'Cast A' } });
  fireEvent.click(key('SAVE SNAPSHOT'));
  await screen.findByText('Cast A saved');
};

it('saves, asks, recalls and takes it back', async () => {
  render(<SnapshotsCard />);
  await saveCastA();
  fireEvent.click(key('Recall Cast A'));
  expect(calls()).toHaveLength(0);
  fireEvent.click(key('RECALL'));
  await screen.findByText('Cast A recalled');
  expect(calls()).toEqual([{ snapshot: cart, safe: NONE }]);
  fireEvent.click(await screen.findByRole('button', { name: 'UNDO RECALL' }));
  await waitFor(() => expect(calls()).toHaveLength(2));
  expect(calls()[1]).toEqual({ snapshot: before, safe: NONE });
  await waitFor(() => expect(screen.queryByRole('button', { name: 'UNDO RECALL' })).toBeNull());
});

it('sends what is safe along, and the undo leaves nothing out', async () => {
  render(<SnapshotsCard />);
  await saveCastA();
  fireEvent.click(key('INPUTS'));
  fireEvent.click(key('Keep track 3'));
  fireEvent.click(key('Recall Cast A'));
  expect(screen.getByRole('dialog')).toHaveTextContent('0 inputs change');
  expect(screen.getByRole('dialog')).toHaveTextContent('Recall Safe keeps INPUTS, track 3');
  fireEvent.click(key('RECALL'));
  await screen.findByText('Cast A recalled');
  expect(calls()[0].safe).toEqual({ ...NONE, inputs: true, tracks: [2] });
  fireEvent.click(key('UNDO RECALL'));
  await waitFor(() => expect(calls()).toHaveLength(2));
  expect(calls()[1].safe).toEqual(NONE);
});

it('asks before it writes over one, and is off while recording', async () => {
  render(<SnapshotsCard />);
  await saveCastA();
  fireEvent.change(screen.getByLabelText('Snapshot name'), { target: { value: 'Cast A' } });
  fireEvent.click(key('SAVE SNAPSHOT'));
  expect(screen.getByRole('dialog', { name: 'Replace Cast A?' })).toBeInTheDocument();
  fireEvent.click(key('CANCEL'));
  useTransportStore.setState({ transport: 'recording' });
  await waitFor(() => expect(key('Recall Cast A')).toBeDisabled());
});

it('says what could not be brought back', async () => {
  invokeMock.mockImplementation(async (c: string) =>
    c === 'recall_snapshot' ? { before, left: ['Track 3 keeps its input'] } : Promise.reject('no'),
  );
  useSnapshotsStore.setState({ list: [{ name: 'Cast B', cart }] });
  render(<SnapshotsCard />);
  fireEvent.click(key('Recall Cast B'));
  fireEvent.click(key('RECALL'));
  expect(await screen.findByText('Cast B recalled. Track 3 keeps its input')).toHaveClass('text-status-warn');
});
