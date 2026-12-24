import { create } from 'zustand';
import { cmdMeasureDrivers, cmdStopMeasuringDrivers } from '../ipc/driverCheck';
import type { DriverVerdict } from '../ipc/driverCheck';

interface DriverCheckState {
  /** `asking` = Windows asks for permission. */
  phase: 'idle' | 'asking' | 'measuring' | 'stopping';
  /** `Date.now()` at the end of the measurement. */
  endsAt: number;
  verdict: DriverVerdict | null;
  /** Why there is no result. */
  problem: string | null;
  start: () => Promise<void>;
  stop: () => void;
}

/** Outside the panel, so that the measurement goes on when another screen is opened. */
export const useDriverCheckStore = create<DriverCheckState>((set, get) => ({
  phase: 'idle',
  endsAt: 0,
  verdict: null,
  problem: null,

  start: async () => {
    if (get().phase !== 'idle') return;
    set({ phase: 'asking', verdict: null, problem: null });
    try {
      const verdict = await cmdMeasureDrivers((secs) => {
        if (get().phase === 'asking') set({ phase: 'measuring', endsAt: Date.now() + secs * 1000 });
      });
      set({ phase: 'idle', verdict });
    } catch (err) {
      set({ phase: 'idle', problem: err instanceof Error ? err.message : String(err) });
    }
  },

  stop: () => {
    if (get().phase !== 'measuring') return;
    set({ phase: 'stopping' });
    void cmdStopMeasuringDrivers().catch(() => undefined);
  },
}));
