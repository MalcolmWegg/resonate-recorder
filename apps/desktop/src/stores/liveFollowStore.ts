import { create } from 'zustand';
import { invokeBridge } from '../ipc/daemonClient';

/** Recogniser pack status from `live_follow_status`. */
export interface LiveFollowPack {
  supported: boolean;
  installed: boolean;
  version: string;
  bytesOnDisk?: number;
}

/** Payload of the backend `script-follow` event. */
export interface ScriptFollowEvent {
  state: 'listening' | 'following' | 'paused' | 'error' | 'stopped';
  scene: string;
  elementId: string | null;
  lineIndex: number | null;
  wordIndex: number | null;
  confidence: number;
  heard: string;
  message: string | null;
}

export type LiveFollowState = 'off' | 'listening' | 'following' | 'paused' | 'error';

interface LiveFollowStore {
  pack: LiveFollowPack | null;
  state: LiveFollowState;
  heard: string;
  message: string | null;
  installing: boolean;
  refreshPack: () => Promise<void>;
  install: () => Promise<void>;
  remove: () => Promise<void>;
  applyEvent: (ev: ScriptFollowEvent) => void;
  setOff: () => void;
}

export const useLiveFollowStore = create<LiveFollowStore>((set) => ({
  pack: null,
  state: 'off',
  heard: '',
  message: null,
  installing: false,
  refreshPack: async () => {
    const pack = await invokeBridge<LiveFollowPack>('live_follow_status').catch(() => null);
    set({ pack });
  },
  install: async () => {
    const got = (n = 0) => set({
      // More than the download itself: it is being taken out of its archive.
      message: n > 60e6 ? 'Downloaded. Unpacking speech recognition…' : `Downloading speech recognition: ${Math.round(n / 1e6)} of about 60 MB`,
    });
    set({ installing: true });
    got();
    const tick = setInterval(() => void invokeBridge<LiveFollowPack>('live_follow_status').then((p) => { if (p && useLiveFollowStore.getState().installing) got(p.bytesOnDisk); }).catch(() => null), 1000);
    try {
      const pack = await invokeBridge<LiveFollowPack>('install_live_follow');
      set({ pack, installing: false, message: pack?.installed ? 'Speech recognition is installed.' : 'The download is not complete. Try again: it goes on where it stopped.' });
    } catch (err) {
      set({ installing: false, message: `Speech recognition was NOT installed: ${String(err)}` });
    } finally {
      clearInterval(tick);
    }
  },
  remove: async () => {
    try {
      await invokeBridge('remove_live_follow');
      set({ message: 'Speech recognition was removed.', state: 'off' });
    } catch (err) {
      set({ message: `Speech recognition was NOT removed: ${String(err)}` });
    }
    await useLiveFollowStore.getState().refreshPack();
  },
  applyEvent: (ev) =>
    set((s) => ({
      state: ev.state === 'stopped' ? 'off' : ev.state,
      heard: ev.heard || s.heard,
      message: ev.message,
    })),
  setOff: () => set({ state: 'off', heard: '', message: null }),
}));

export const cmdStartLiveFollow = (scene: string, lines: { scene: string; elementId: string; character: string; text: string }[]) =>
  invokeBridge<boolean>('start_live_follow', { scene, lines });
export const cmdStopLiveFollow = () => invokeBridge<void>('stop_live_follow');
export const cmdLiveFollowNewTake = () => invokeBridge<void>('live_follow_new_take');
