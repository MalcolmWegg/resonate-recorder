import { cmdSetMonitorState, cmdSetPreRollSecs } from '../ipc/commands';
import { create } from 'zustand';
import type { StatusBanner, TransportState } from '../ipc/types';

interface TransportStoreState {
  transport: TransportState;
  timecode: string;
  tcSource: string;
  tcLocked: boolean;
  fps: string;
  sampleRate: number;
  bitDepth: number;
  preRollSecs: number;
  preRollEnabled: boolean;
  toneActive: boolean;
  holdToneOnRec: boolean;
  recStartedAtMs: number | null;
  recStartTc: string;
  banners: StatusBanner[];
  /** Alerts of the recorder that were dismissed: code -> message. A new message shows again. */
  hidden: Record<string, string>;
  setTransport: (transport: TransportState) => void;
  setTimecode: (timecode: string) => void;
  setFps: (fps: string) => void;
  setSampleRate: (rate: number) => boolean;
  setBitDepth: (depth: number) => boolean;
  togglePreRoll: () => void;
  cyclePreRollSecs: () => void;
  toggleTone: () => void;
  toggleHoldToneOnRec: () => void;
  pushBanner: (banner: StatusBanner) => void;
  dismissBanner: (code: string) => void;
  hideBanner: (banner: StatusBanner) => void;
  forgetHidden: (stillRaised: Set<string>) => void;
  markRecStarted: (tc: string) => void;
}

export const useTransportStore = create<TransportStoreState>((set, get) => ({
  transport: 'idle',
  timecode: '00:00:00:00',
  tcSource: 'TOD (system clock)',
  tcLocked: false,
  fps: '23.976',
  sampleRate: 48000,
  bitDepth: 24,
  preRollSecs: 5,
  preRollEnabled: true,
  toneActive: false,
  holdToneOnRec: false,
  recStartedAtMs: null,
  recStartTc: '00:00:00:00',
  banners: [],
  hidden: {},
  setTransport: (transport) => set({ transport }),
  setTimecode: (timecode) => set({ timecode }),
  setFps: (fps) => {
    if (get().transport === 'recording') return;
    set({ fps });
  },
  setSampleRate: (sampleRate) => {
    if (get().transport === 'recording') return false;
    set({ sampleRate });
    return true;
  },
  setBitDepth: (bitDepth) => {
    if (get().transport === 'recording') return false;
    set({ bitDepth });
    return true;
  },
  togglePreRoll: () =>
    set((s) => {
      // The recorder refuses this while a take rolls.
      if (s.transport === 'recording') return s;
      const nextEnabled = !s.preRollEnabled;
      void cmdSetPreRollSecs(nextEnabled ? s.preRollSecs : 0).catch(() => null);
      return { preRollEnabled: nextEnabled };
    }),
  cyclePreRollSecs: () =>
    set((s) => {
      if (s.transport === 'recording') return s;
      const order = [5, 10, 15, 0];
      const cur = s.preRollEnabled ? s.preRollSecs : 0;
      const idx = order.indexOf(cur);
      const next = order[(idx + 1) % order.length];
      void cmdSetPreRollSecs(next).catch(() => null);
      return { preRollEnabled: next > 0, preRollSecs: next > 0 ? next : s.preRollSecs };
    }),
  toggleTone: () => set((s) => ({ toneActive: !s.toneActive })),
  toggleHoldToneOnRec: () => {
    const holdToneOnRec = !get().holdToneOnRec;
    set({ holdToneOnRec });
    void cmdSetMonitorState({ holdToneOnRec }).catch(() => set({ holdToneOnRec: !holdToneOnRec }));
  },
  pushBanner: (banner) =>
    set((s) => ({
      banners: [...s.banners.filter((b) => b.code !== banner.code), banner],
    })),
  dismissBanner: (code) =>
    set((s) => ({
      banners: s.banners.filter((b) => b.code !== code),
    })),
  hideBanner: ({ code, message }) =>
    set((s) => ({
      banners: s.banners.filter((b) => b.code !== code),
      hidden: { ...s.hidden, [code]: message },
    })),
  forgetHidden: (stillRaised) =>
    set((s) => {
      const kept = Object.entries(s.hidden).filter(([code]) => stillRaised.has(code));
      return kept.length === Object.keys(s.hidden).length ? s : { hidden: Object.fromEntries(kept) };
    }),
  markRecStarted: (tc) => set({ recStartedAtMs: Date.now(), recStartTc: tc }),
}));
