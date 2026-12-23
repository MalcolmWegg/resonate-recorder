import { create } from 'zustand';
import { createInitialSnapshot } from '../ipc/virtualSim';
import type { MeterTap, MonitorState, SoloMode } from '../ipc/types';

/** SLATE and PRIVATE LINE belong to the output mixer: see `outputMatrixStore`. */
type HeadphoneState = Omit<MonitorState, 'slateActive' | 'privateLineActive'>;

interface MonitorStoreState extends HeadphoneState {
  setOutputMode: (mode: MonitorState['outputMode']) => void;
  setSource: (source: MonitorState['source']) => void;
  setSoloMode: (mode: SoloMode) => void;
  toggleDim: () => void;
  togglePrintSlateToIsos: () => void;
  toggleMixLimiter: () => void;
  setMeterTap: (tap: MeterTap) => void;
  setLevelPct: (pct: number) => void;
}

const initial = createInitialSnapshot().monitor;

export const useMonitorStore = create<MonitorStoreState>((set) => ({
  outputMode: initial.outputMode,
  source: initial.source,
  soloMode: initial.soloMode,
  dim: initial.dim,
  printSlateToIsos: initial.printSlateToIsos,
  mixLimiterEnabled: initial.mixLimiterEnabled,
  meterTap: initial.meterTap,
  levelPct: initial.levelPct,
  setOutputMode: (outputMode) => set({ outputMode }),
  setSource: (source) => set({ source }),
  setSoloMode: (soloMode) => set({ soloMode }),
  toggleDim: () => set((s) => ({ dim: !s.dim })),
  togglePrintSlateToIsos: () => set((s) => ({ printSlateToIsos: !s.printSlateToIsos })),
  toggleMixLimiter: () => set((s) => ({ mixLimiterEnabled: !s.mixLimiterEnabled })),
  setMeterTap: (meterTap) => set({ meterTap }),
  setLevelPct: (levelPct) => set({ levelPct: Math.max(0, Math.min(100, levelPct)) }),
}));
