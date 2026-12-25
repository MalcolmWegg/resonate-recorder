/** SAVE LAST and RESCUE may only show what the recorder has really written. */
import { renderHook } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

import { useRescueHandlers } from '../components/settings/useRescueHandlers';
import { resetBackendSyncForTests } from '../ipc/backendSync';
import { createInitialSnapshot } from '../ipc/seedData';
import type { FullStateSnapshot } from '../ipc/types';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useSlateStore } from '../stores/slateStore';
import { useTakesStore } from '../stores/takesStore';
import { useTransportStore } from '../stores/transportStore';

const rescued = {
  ...createInitialSnapshot().takes[0],
  id: 'rescue-1',
  take: 4,
  filename: '12A_T04_RESCUE.WAV',
  durationSecs: 60,
};
const after = { ...createInitialSnapshot(), take: 5, takes: [rescued], banners: [] } as FullStateSnapshot;
const answer = async (cmd: string) =>
  cmd === 'get_full_state' ? after : cmd === 'rescue_missed_take' ? rescued : Promise.reject('not asked');
const settled = () => new Promise((r) => setTimeout(r, 20));

beforeEach(() => {
  (window as unknown as { __TAURI_INTERNALS__: object }).__TAURI_INTERNALS__ = {};
  resetBackendSyncForTests();
  useTransportStore.setState({ banners: [], transport: 'idle' });
  useTakesStore.setState({ takes: [] });
  useSlateStore.setState({ scene: '12A', take: 4 });
  invokeMock.mockReset();
});
afterEach(() => {
  delete (window as unknown as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__;
});

it('SAVE LAST invents no take when nothing could be saved', async () => {
  invokeMock.mockImplementation(() => Promise.reject('no live input is buffered'));
  useIntelligenceStore.getState().saveTimeMachineRehearsal(false);
  await settled();
  expect(useTakesStore.getState().takes).toHaveLength(0);
  expect(useSlateStore.getState().take).toBe(4);
  expect(useIntelligenceStore.getState().timeMachine.lastSavedMessage).not.toMatch(/^SAVED/);
  expect(useTransportStore.getState().banners.map((b) => b.message).join()).toContain('no live input');
});

it('SAVE LAST names the real file and its real length', async () => {
  invokeMock.mockImplementation(answer);
  useIntelligenceStore.setState((s) => ({ timeMachine: { ...s.timeMachine, captureWindowSecs: 300 } }));
  useIntelligenceStore.getState().saveTimeMachineRehearsal(false);
  await settled();
  expect(useIntelligenceStore.getState().timeMachine.lastSavedMessage).toBe('SAVED 12A_T04_RESCUE.WAV (ONLY 60s WERE THERE)');
});

it('after a rescue the slate shows the number the next take will get', async () => {
  invokeMock.mockImplementation(answer);
  const cfg = { enabled: true, targetDir: '/x', maxGb: 25, trackMode: 'mix_only' as const, customTrackIndices: [0] };
  const { result } = renderHook(() => useRescueHandlers(cfg, () => undefined));
  await result.current.handleRescue(180);
  expect(useSlateStore.getState().take).toBe(5);
  expect(useTakesStore.getState().takes).toEqual([rescued]);
});
