import { create } from 'zustand';
import { invokeBridge } from '../ipc/daemonClient';

/** `transcript-status` event: a take that has no transcript (yet). */
export interface TranscriptStatus {
  takeId: string;
  state: 'working' | 'none' | 'failed';
  message: string;
}

/** Said by `transcribe_queue.rs`. */
const NOT_INSTALLED = 'no speech recognition is installed';

export type PlaybackTab = 'takes' | 'cues';

interface TakeReviewStore {
  tab: PlaybackTab;
  setTab: (tab: PlaybackTab) => void;
  /** `null` = not asked yet. */
  engineReady: boolean | null;
  refreshEngine: () => Promise<void>;
  status: Record<string, TranscriptStatus>;
  applyStatus: (s: TranscriptStatus) => void;
  clearStatus: (takeId: string) => void;
  transcribe: (takeId: string) => Promise<void>;
}

export const useTakeReviewStore = create<TakeReviewStore>((set) => ({
  tab: 'takes',
  setTab: (tab) => set({ tab }),
  engineReady: null,
  refreshEngine: async () => {
    const ready = await invokeBridge<boolean>('speech_engine_ready').catch(() => false);
    set((st) => ({
      engineReady: ready ?? false,
      // It is installed now: nothing failed any more, these takes just have no transcript yet.
      status: ready ? Object.fromEntries(Object.entries(st.status).filter(([, s]) => s.message !== NOT_INSTALLED)) : st.status,
    }));
  },
  status: {},
  applyStatus: (s) => set((st) => ({ status: { ...st.status, [s.takeId]: s } })),
  clearStatus: (takeId) =>
    set((st) => {
      const status = { ...st.status };
      delete status[takeId];
      return { status };
    }),
  transcribe: async (takeId) => {
    const put = (state: TranscriptStatus['state'], message = '') =>
      set((st) => ({ status: { ...st.status, [takeId]: { takeId, state, message } } }));
    put('working');
    try {
      await invokeBridge<void>('transcribe_take', { takeId });
    } catch (err) {
      put('failed', String(err));
    }
  },
}));
