import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const invokeMock = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }));
const heard = vi.hoisted(() => ({ tell: (_: { payload: unknown }) => undefined as void }));
vi.mock('@tauri-apps/api/event', () => ({ listen: async (_: string, fn: typeof heard.tell) => { heard.tell = fn; return () => undefined; } }));

import { useLiveScriptFollow } from '../hooks/useLiveScriptFollow';
import { useSidesAutoFollow } from '../hooks/useSidesAutoFollow';
import type { SidesDocumentItem } from '../ipc/intelligenceTypes';
import type { TrackInfo } from '../ipc/types';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useLiveFollowStore, type LiveFollowPack } from '../stores/liveFollowStore';
import { useSlateStore } from '../stores/slateStore';
import { useTracksStore } from '../stores/tracksStore';

const scene = (sceneNumber: string) => ({
  sceneNumber,
  heading: 'INT. TRUCK',
  revised: false,
  elements: [{ id: `line-${sceneNumber}`, kind: 'dialogue' as const, revised: false, block: { character: 'MARA', lines: ['Say it.'], revised: false, takeLinks: [] } }],
});
const doc = { title: 'X', revisionColor: 'White', twoUpDetected: false, watermarksStripped: 0, rawPdfAvailable: false, scenes: [scene('12'), scene('14')] } as unknown as SidesDocumentItem;
const now = () => useIntelligenceStore.getState();

beforeEach(() => {
  window.__TAURI_INTERNALS__ = {};
  invokeMock.mockReset().mockResolvedValue(true);
  useSlateStore.setState({ scene: '14' });
  useTracksStore.setState({ tracks: [{ index: 0, number: 1, name: 'LAV MARA' } as TrackInfo] });
  // Heard before: a line of scene 12.
  useIntelligenceStore.setState({ sidesDoc: doc, sidesManualScene: null, sidesHeardScene: '12', activeElementId: 'line-12', autoFollowEnabled: false, autoFollowManualPaused: false });
});

describe('auto-follow that has just been turned on', () => {
  it('shows the scene of the slate and lights no line until one is heard', async () => {
    invokeMock.mockResolvedValue({ installed: true });
    useLiveFollowStore.setState({ pack: { installed: true } as LiveFollowPack, state: 'off' });
    renderHook(() => useLiveScriptFollow());
    act(() => now().toggleAutoFollow());
    await waitFor(() => expect([now().sidesHeardScene, now().activeElementId]).toEqual([null, null]));
  });

  it('leaves the page where a person scrolled to, also when another scene is heard', async () => {
    invokeMock.mockResolvedValue({ installed: true });
    useLiveFollowStore.setState({ pack: { installed: true } as LiveFollowPack, state: 'off' });
    renderHook(() => useLiveScriptFollow());
    act(() => now().toggleAutoFollow());
    await waitFor(() => expect(now().sidesHeardScene).toBeNull());
    const hear = () => act(() => heard.tell({ payload: { state: 'following', elementId: 'line-12' } }));
    act(() => now().pauseAutoFollowFromScroll());
    hear();
    expect([now().sidesHeardScene, now().activeElementId]).toEqual([null, 'line-12']);
    act(() => now().resumeAutoFollow());
    hear();
    expect(now().sidesHeardScene).toBe('12');
  });

  it('does not light the first line from the meters before anybody speaks', () => {
    useLiveFollowStore.setState({ pack: null, state: 'off' });
    renderHook(() => useSidesAutoFollow());
    act(() => now().toggleAutoFollow());
    expect(now().activeElementId).toBeNull();
    expect(now().nextSpeakerLabel).toContain('MARA');
  });
});

describe('the speech download', () => {
  it('never counts past its size', async () => {
    vi.useFakeTimers();
    let done: (v: unknown) => void = () => undefined;
    invokeMock.mockImplementation((cmd: string) => (cmd === 'install_live_follow' ? new Promise((r) => { done = r; }) : Promise.resolve({ installed: false, bytesOnDisk: 70_000_000 })));
    const job = useLiveFollowStore.getState().install();
    await vi.advanceTimersByTimeAsync(1100);
    expect(useLiveFollowStore.getState().message).toContain('Unpacking');
    done({ installed: true });
    await job;
    vi.useRealTimers();
  });
});
