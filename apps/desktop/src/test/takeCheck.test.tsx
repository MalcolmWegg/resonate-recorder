/** The take check says what it has heard, and nothing about a take it has not read. */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

import { TakeCheckPanel } from '../components/playback/TakeCheckPanel';
import { CheckPill } from '../components/top-bar/CheckPill';
import type { CheckFound, CheckReport, TakeCheck } from '../ipc/takeCheck';
import { useTransportStore } from '../stores/transportStore';

const hit: CheckFound = { track: 1, name: 'LAV 2', kind: 'DROPOUT', detail: '40 ms', sec: 12.5, lengthSecs: 0.04, tc: '01:00:12:12' };
const report = (change: Partial<CheckReport> = {}): CheckReport => ({
  takeId: 'tk-1', done: true, failed: null, readSecs: 60, found: [], more: 0, loudest: 'BOOM -12.0 dBFS', ...change,
});
const onListen = vi.fn();
let state: TakeCheck;
const show = (disabled = false) => render(<TakeCheckPanel takeId="tk-1" disabled={disabled} onListen={onListen} />);

beforeEach(() => {
  (window as unknown as { __TAURI_INTERNALS__: object }).__TAURI_INTERNALS__ = {};
  state = { when: 'after', now: null, report: null, latest: null, waiting: false };
  useTransportStore.setState({ transport: 'idle' });
  onListen.mockReset();
  invokeMock.mockReset();
  invokeMock.mockImplementation(async (c: string) => (c === 'get_take_check' ? structuredClone(state) : null));
});
afterEach(() => {
  delete (window as unknown as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__;
});

it('lists a place by track and timecode and plays that track from just before it', async () => {
  state.report = report({ found: [hit] });
  show();
  fireEvent.click(await screen.findByRole('button', { name: /LAV 2 DROPOUT.*01:00:12:12.*40 ms/ }));
  expect(onListen).toHaveBeenCalledWith(1, 11.5);
  expect(screen.getByRole('status')).toHaveTextContent('1 PLACE TO LISTEN TO. LOUDEST: BOOM -12.0 dBFS.');
});

it('says NOTHING FOUND only of a take it has read', async () => {
  show();
  expect(await screen.findByText(/Not checked yet/)).toBeInTheDocument();
  state.report = report({ failed: 'THE TAKE CANNOT BE READ (gone)' });
  fireEvent.click(screen.getByRole('button', { name: 'CHECK TAKE' }));
  expect(await screen.findByText('THE TAKE CANNOT BE READ (gone)')).toBeInTheDocument();
  expect(screen.queryByText(/NOTHING FOUND/)).toBeNull();
  state.report = report();
  fireEvent.click(screen.getByRole('button', { name: 'CHECK AGAIN' }));
  expect(await screen.findByText(/^NOTHING FOUND/)).toBeInTheDocument();
  expect(invokeMock).toHaveBeenCalledWith('check_take', { takeId: 'tk-1' });
});

it('keeps when it is to listen, and is off while recording', async () => {
  show(true);
  expect(screen.getByRole('button', { name: 'CHECK TAKE' })).toBeDisabled();
  fireEvent.click(screen.getByRole('button', { name: 'WHILE IT ROLLS' }));
  await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('set_take_check', { when: 'rolling' }));
});

it('the pill shows trouble in the rolling take, never the one before it', async () => {
  state.latest = report({ found: [hit] });
  const { unmount } = render(<CheckPill />);
  expect(await screen.findByTestId('check-pill')).toHaveTextContent('CHECK 1');
  unmount();
  useTransportStore.setState({ transport: 'recording' });
  const second = render(<CheckPill />);
  await waitFor(() => expect(invokeMock.mock.calls.length).toBeGreaterThan(1));
  expect(screen.queryByTestId('check-pill')).toBeNull();
  second.unmount();
  state.now = report({ takeId: '', done: false, found: [hit, { ...hit, sec: 20, kind: 'CLIP' }] });
  render(<CheckPill />);
  expect(await screen.findByTestId('check-pill')).toHaveTextContent('LAV 2 CLIP');
});
