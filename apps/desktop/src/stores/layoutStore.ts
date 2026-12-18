import { create } from 'zustand';
import type { ActiveView, ThemeMode, UiScale } from '../ipc/types';

interface LayoutStoreState {
  activeView: ActiveView;
  theme: ThemeMode;
  uiScale: UiScale;
  tcFontSize: 48 | 64;
  meterOrientation: 'horizontal' | 'vertical';
  meterDecayDbPerSec: number;
  meterPeakHoldSecs: number;
  showRmsOverlay: boolean;
  compactRows: boolean;
  reportModalOpen: boolean;
  guestLocked: boolean;
  guestPin: string;
  setActiveView: (view: ActiveView) => void;
  toggleTheme: () => void;
  setTheme: (theme: ThemeMode) => void;
  setUiScale: (scale: UiScale) => void;
  setTcFontSize: (size: 48 | 64) => void;
  toggleMeterOrientation: () => void;
  setMeterDecay: (dbPerSec: number) => void;
  setMeterPeakHold: (secs: number) => void;
  toggleShowRmsOverlay: () => void;
  toggleCompactRows: () => void;
  setReportModalOpen: (open: boolean) => void;
  toggleGuestLock: () => void;
}

export const useLayoutStore = create<LayoutStoreState>((set) => ({
  activeView: 'cart',
  theme: 'dark',
  uiScale: 100,
  tcFontSize: 48,
  meterOrientation: 'horizontal',
  meterDecayDbPerSec: 54,
  meterPeakHoldSecs: 1.5,
  showRmsOverlay: false,
  compactRows: true,
  reportModalOpen: false,
  guestLocked: false,
  guestPin: '482190',
  setActiveView: (activeView) => set({ activeView }),
  toggleTheme: () =>
    set((s) => {
      const next: ThemeMode = s.theme === 'dark' ? 'sun' : 'dark';
      if (typeof document !== 'undefined') {
        document.documentElement.setAttribute('data-theme', next);
      }
      return { theme: next };
    }),
  setTheme: (theme) => {
    if (typeof document !== 'undefined') {
      document.documentElement.setAttribute('data-theme', theme);
    }
    set({ theme });
  },
  setUiScale: (uiScale) => set({ uiScale }),
  setTcFontSize: (tcFontSize) => set({ tcFontSize }),
  toggleMeterOrientation: () =>
    set((s) => ({
      meterOrientation: s.meterOrientation === 'horizontal' ? 'vertical' : 'horizontal',
    })),
  setMeterDecay: (meterDecayDbPerSec) => set({ meterDecayDbPerSec }),
  setMeterPeakHold: (meterPeakHoldSecs) => set({ meterPeakHoldSecs }),
  toggleShowRmsOverlay: () => set((s) => ({ showRmsOverlay: !s.showRmsOverlay })),
  toggleCompactRows: () => set((s) => ({ compactRows: !s.compactRows })),
  setReportModalOpen: (reportModalOpen) => set({ reportModalOpen }),
  toggleGuestLock: () => set((s) => ({ guestLocked: !s.guestLocked })),
}));
