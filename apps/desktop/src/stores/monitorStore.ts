import { create } from 'zustand';
import { createInitialSnapshot } from '../ipc/virtualSim';
import type { MeterTap, MonitorState, SoloMode } from '../ipc/types';

interface MonitorStoreState extends MonitorState {
  setOutputMode: (mode: MonitorState['outputMode']) => void;
  setSource: (source: MonitorState['source']) => void;
  setSoloMode: (mode: SoloMode) => void;
  toggleDim: () => void;
  toggleSlate: () => void;
  togglePrivateLine: () => void;
  togglePrintSlateToIsos: () => void;
  toggleMixLimiter: () => void;
  setMeterTap: (tap: MeterTap) => void;
  setLevelPct: (pct: number) => void;
}

const initial = createInitialSnapshot().monitor;

export const useMonitorStore = create<MonitorStoreState>((set) => ({
  ...initial,
  setOutputMode: (outputMode) => set({ outputMode }),
  setSource: (source) => set({ source }),
  setSoloMode: (soloMode) => set({ soloMode }),
  toggleDim: () => set((s) => ({ dim: !s.dim })),
  toggleSlate: () =>
    set((s) => ({
      slateActive: !s.slateActive,
      privateLineActive: !s.slateActive ? false : s.privateLineActive,
    })),
  // Q62: Private Line (PL) routes strictly to Boom Op IFB — hard-blocked from Mix/REC
  togglePrivateLine: () =>
    set((s) => ({
      privateLineActive: !s.privateLineActive,
      slateActive: !s.privateLineActive ? false : s.slateActive,
    })),
  togglePrintSlateToIsos: () => set((s) => ({ printSlateToIsos: !s.printSlateToIsos })),
  toggleMixLimiter: () => set((s) => ({ mixLimiterEnabled: !s.mixLimiterEnabled })),
  setMeterTap: (meterTap) => set({ meterTap }),
  setLevelPct: (levelPct) => set({ levelPct: Math.max(0, Math.min(100, levelPct)) }),
}));
