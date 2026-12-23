/** The Always-Record card must show what the recorder does, not what was clicked last week. */
import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

import { AlwaysRecordCard } from '../components/settings/AlwaysRecordCard';

const off = { enabled: false, targetDir: '', maxGb: 25, trackMode: 'mix_only', customTrackIndices: [0, 1] };

beforeEach(() => {
  (window as unknown as { __TAURI_INTERNALS__: object }).__TAURI_INTERNALS__ = {};
  window.localStorage.clear();
  invokeMock.mockReset();
});
afterEach(() => {
  delete (window as unknown as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__;
});

it('does not say ON after a restart while the recorder has it off', async () => {
  window.localStorage.setItem(
    'resonate.alwaysrec.v1',
    JSON.stringify({ ...off, enabled: true, targetDir: '/media/scratch' }),
  );
  invokeMock.mockImplementation(async (cmd: string) => (cmd === 'get_always_record_config' ? off : null));
  render(<AlwaysRecordCard />);
  await new Promise((r) => setTimeout(r, 20));
  expect(screen.getByRole('button', { name: /ALWAYS-REC/ })).toHaveTextContent('ALWAYS-REC OFF');
});

it('says so when the recorder refuses to switch it on', async () => {
  invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === 'set_always_record_config') return Promise.reject('create _AlwaysRecord dir: Permission denied');
    return cmd === 'get_always_record_config' ? off : null;
  });
  render(<AlwaysRecordCard />);
  fireEvent.click(screen.getByRole('button', { name: /ALWAYS-REC OFF/ }));
  expect(await screen.findByText(/Permission denied/)).toBeInTheDocument();
  expect(screen.queryByText(/ARMED \(/)).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: /ALWAYS-REC/ })).toHaveTextContent('ALWAYS-REC OFF');
});
