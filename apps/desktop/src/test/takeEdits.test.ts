/** An edit the recorder refuses must be seen, and must not stay on the screen as if it were done. */
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

import { createInitialSnapshot } from '../ipc/seedData';
import type { FullStateSnapshot } from '../ipc/types';
import { resetBackendSyncForTests } from '../ipc/backendSync';
import { useTakesStore } from '../stores/takesStore';
import { useTransportStore } from '../stores/transportStore';

const take = { ...createInitialSnapshot().takes[0], id: 'tk-1', circled: false };
const state = { ...createInitialSnapshot(), takes: [take], banners: [] } as FullStateSnapshot;

beforeEach(() => {
  (window as unknown as { __TAURI_INTERNALS__: object }).__TAURI_INTERNALS__ = {};
  resetBackendSyncForTests();
  useTransportStore.setState({ banners: [] });
  useTakesStore.setState({ takes: [take] });
  invokeMock.mockReset();
  invokeMock.mockImplementation(async (cmd: string) =>
    cmd === 'get_full_state' ? state : Promise.reject('the drive is gone'),
  );
});
afterEach(() => {
  delete (window as unknown as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__;
});

const settled = () => new Promise((r) => setTimeout(r, 20));
const shown = () => useTransportStore.getState().banners.map((b) => b.message).join(' | ');

it('a refused circle is reported and taken back', async () => {
  useTakesStore.getState().toggleCircle('tk-1');
  await settled();
  expect(shown()).toContain('the drive is gone');
  expect(useTakesStore.getState().takes[0].circled).toBe(false);
});

it('a take that could not be deleted comes back', async () => {
  useTakesStore.getState().deleteTake('tk-1');
  await settled();
  expect(shown()).toContain('the drive is gone');
  expect(useTakesStore.getState().takes).toHaveLength(1);
});
