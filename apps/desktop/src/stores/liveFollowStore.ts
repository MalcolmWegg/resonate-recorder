import { create } from 'zustand';
import { invokeBridge } from '../ipc/daemonClient';

/** Recogniser pack status from `live_follow_status`. */
export interface LiveFollowPack {
  supported: boolean;
  installed: boolean;
  version: string;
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
    set({ installing: true, message: 'Downloading live follow pack (about 60 MB)...' });
    try {
      const pack = await invokeBridge<LiveFollowPack>('install_live_follow');
      set({ pack, installing: false, message: pack?.installed ? 'Live follow installed.' : 'Install incomplete.' });
    } catch (err) {
      set({ installing: false, message: `Live follow install failed: ${String(err)}` });
    }
  },
  applyEvent: (ev) =>
    set((s) => ({
      state: ev.state === 'stopped' ? 'off' : ev.state,
      heard: ev.heard || s.heard,
      message: ev.message,
    })),
  setOff: () => set({ state: 'off', heard: '', message: null }),
}));

export const cmdStartLiveFollow = (scene: string, lines: { elementId: string; character: string; text: string }[]) =>
  invokeBridge<boolean>('start_live_follow', { scene, lines });
export const cmdStopLiveFollow = () => invokeBridge<void>('stop_live_follow');
export const cmdLiveFollowNewTake = () => invokeBridge<void>('live_follow_new_take');
