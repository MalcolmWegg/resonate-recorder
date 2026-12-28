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
  setPreRoll: (secs: number) => void;
  toggleTone: () => void;
  toggleHoldToneOnRec: () => void;
  pushBanner: (banner: StatusBanner) => void;
  dismissBanner: (code: string) => void;
  hideBanner: (banner: StatusBanner) => void;
  forgetHidden: (stillRaised: Set<string>) => void;
  markRecStarted: (tc: string) => void;
}

/** What the recorder has, while changes of the pre-roll are on their way to it. */
let preRollInForce: Pick<TransportStoreState, 'preRollEnabled' | 'preRollSecs'> | null = null;
let preRollAsked = 0;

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
  togglePreRoll: () => {
    const { transport, preRollEnabled, preRollSecs, setPreRoll } = get();
    // The recorder refuses this while a take rolls.
    if (transport !== 'recording') setPreRoll(preRollEnabled ? 0 : preRollSecs);
  },
  cyclePreRollSecs: () => {
    const { transport, preRollEnabled, preRollSecs, setPreRoll } = get();
    if (transport === 'recording') return;
    const order = [5, 10, 15, 0];
    const idx = order.indexOf(preRollEnabled ? preRollSecs : 0);
    setPreRoll(order[(idx + 1) % order.length]);
  },
  setPreRoll: (secs) => {
    const { preRollEnabled, preRollSecs } = get();
    const next = { preRollEnabled: secs > 0, preRollSecs: secs > 0 ? secs : preRollSecs };
    preRollInForce ??= { preRollEnabled, preRollSecs };
    const asked = ++preRollAsked;
    set(next);
    const settle = () => {
      // Only the last answer counts for the screen.
      if (asked !== preRollAsked) return;
      if (preRollInForce) set(preRollInForce);
      preRollInForce = null;
    };
    cmdSetPreRollSecs(secs).then(() => {
      preRollInForce = next;
      settle();
    }, (err) => {
      settle();
      get().pushBanner({ id: 'b-PRE_ROLL', severity: 'WARNING', code: 'PRE_ROLL', message: `Pre-roll was not changed: ${String(err)}` });
    });
  },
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
    set((s) => (s.banners.some((b) => b.code === code) ? { banners: s.banners.filter((b) => b.code !== code) } : s)),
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
