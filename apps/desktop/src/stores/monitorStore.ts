import { create } from 'zustand';
import { createInitialSnapshot } from '../ipc/virtualSim';
import type { MeterTap, MonitorState, SoloMode } from '../ipc/types';
import { remember, remembered } from './remember';

/** SLATE and PRIVATE LINE belong to the output mixer: see `outputMatrixStore`. */
type HeadphoneState = Omit<MonitorState, 'slateActive' | 'privateLineActive' | 'outputMode'>;

interface MonitorStoreState extends HeadphoneState {
  setSource: (source: MonitorState['source']) => void;
  setSoloMode: (mode: SoloMode) => void;
  toggleDim: () => void;
  togglePrintSlateToIsos: () => void;
  toggleMixLimiter: () => void;
  setMeterTap: (tap: MeterTap) => void;
  setLevelPct: (pct: number) => void;
}

const initial = createInitialSnapshot().monitor;
const SOLO_KEY = 'resonate.soloMode.v1';

export const useMonitorStore = create<MonitorStoreState>((set) => ({
  source: initial.source,
  soloMode: remembered(SOLO_KEY, initial.soloMode),
  dim: initial.dim,
  printSlateToIsos: initial.printSlateToIsos,
  mixLimiterEnabled: initial.mixLimiterEnabled,
  meterTap: initial.meterTap,
  levelPct: initial.levelPct,
  setSource: (source) => set({ source }),
  setSoloMode: (soloMode) => {
    set({ soloMode });
    remember(SOLO_KEY, soloMode);
  },
  toggleDim: () => set((s) => ({ dim: !s.dim })),
  togglePrintSlateToIsos: () => set((s) => ({ printSlateToIsos: !s.printSlateToIsos })),
  toggleMixLimiter: () => set((s) => ({ mixLimiterEnabled: !s.mixLimiterEnabled })),
  setMeterTap: (meterTap) => set({ meterTap }),
  setLevelPct: (levelPct) => set({ levelPct: Math.max(0, Math.min(100, levelPct)) }),
}));
