import { create } from 'zustand';
import type { ActiveView, RowDensity, ThemeMode, UiScale } from '../ipc/types';

const STORAGE_KEY = 'resonate.layout.v1';

interface PersistedLayout {
  theme: ThemeMode;
  uiScale: UiScale;
  tcFontSize: 48 | 64;
  rowDensity: RowDensity;
  meterOrientation: 'horizontal' | 'vertical';
  meterDecayDbPerSec: number;
  meterPeakHoldSecs: number;
  showRmsOverlay: boolean;
  takeBrowserOpen: boolean;
}

function loadPersisted(): Partial<PersistedLayout> {
  if (typeof window === 'undefined' || !window.localStorage) return {};
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return {};
    return JSON.parse(raw) as Partial<PersistedLayout>;
  } catch {
    return {};
  }
}

function savePersisted(next: PersistedLayout): void {
  if (typeof window === 'undefined' || !window.localStorage) return;
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  } catch {
    // Ignore quota/private-mode storage errors
  }
}

function syncThemeAttr(theme: ThemeMode): void {
  if (typeof document !== 'undefined') {
    document.documentElement.setAttribute('data-theme', theme);
  }
}

interface LayoutStoreState extends PersistedLayout {
  activeView: ActiveView;
  compactRows: boolean;
  reportModalOpen: boolean;
  shortcutsOpen: boolean;
  guestLocked: boolean;
  statusMessage: string;
  setActiveView: (view: ActiveView) => void;
  toggleTheme: () => void;
  setTheme: (theme: ThemeMode) => void;
  setUiScale: (scale: UiScale) => void;
  setTcFontSize: (size: 48 | 64) => void;
  setRowDensity: (density: RowDensity) => void;
  cycleRowDensity: () => void;
  toggleMeterOrientation: () => void;
  setMeterDecay: (dbPerSec: number) => void;
  setMeterPeakHold: (secs: number) => void;
  toggleShowRmsOverlay: () => void;
  toggleCompactRows: () => void;
  toggleTakeBrowser: () => void;
  setTakeBrowserOpen: (open: boolean) => void;
  setReportModalOpen: (open: boolean) => void;
  setShortcutsOpen: (open: boolean) => void;
  toggleShortcutsOpen: () => void;
  toggleGuestLock: () => void;
  setStatusMessage: (msg: string) => void;
}

const saved = loadPersisted();
const initialTheme: ThemeMode = saved.theme === 'sun' ? 'sun' : 'dark';
syncThemeAttr(initialTheme);

const initialRowDensity: RowDensity =
  saved.rowDensity === 'compact' || saved.rowDensity === 'large' ? saved.rowDensity : 'normal';

const DENSITY_ORDER: RowDensity[] = ['compact', 'normal', 'large'];

function persistFrom(s: LayoutStoreState): void {
  savePersisted({
    theme: s.theme,
    uiScale: s.uiScale,
    tcFontSize: s.tcFontSize,
    rowDensity: s.rowDensity,
    meterOrientation: s.meterOrientation,
    meterDecayDbPerSec: s.meterDecayDbPerSec,
    meterPeakHoldSecs: s.meterPeakHoldSecs,
    showRmsOverlay: s.showRmsOverlay,
    takeBrowserOpen: s.takeBrowserOpen,
  });
}

export const useLayoutStore = create<LayoutStoreState>((set, get) => ({
  activeView: 'cart',
  theme: initialTheme,
  uiScale: saved.uiScale ?? 100,
  tcFontSize: saved.tcFontSize === 64 ? 64 : 48,
  rowDensity: initialRowDensity,
  meterOrientation: saved.meterOrientation ?? 'horizontal',
  meterDecayDbPerSec: saved.meterDecayDbPerSec ?? 54,
  meterPeakHoldSecs: saved.meterPeakHoldSecs ?? 1.5,
  showRmsOverlay: saved.showRmsOverlay ?? false,
  compactRows: initialRowDensity === 'compact',
  takeBrowserOpen: saved.takeBrowserOpen ?? false,
  reportModalOpen: false,
  shortcutsOpen: false,
  guestLocked: false,
  // Last UI event; the footer prefixes the live transport state itself.
  statusMessage: '',
  setActiveView: (activeView) => set({ activeView }),
  toggleTheme: () => {
    const next: ThemeMode = get().theme === 'dark' ? 'sun' : 'dark';
    syncThemeAttr(next);
    set({ theme: next, statusMessage: next === 'sun' ? 'Sun / Exterior daylight mode ON' : 'Dark cart mode ON' });
    persistFrom(get());
  },
  setTheme: (theme) => {
    syncThemeAttr(theme);
    set({ theme });
    persistFrom(get());
  },
  setUiScale: (uiScale) => {
    set({ uiScale, statusMessage: `UI Scale set to ${uiScale}%` });
    persistFrom(get());
  },
  setTcFontSize: (tcFontSize) => {
    set({ tcFontSize });
    persistFrom(get());
  },
  setRowDensity: (rowDensity) => {
    set({ rowDensity, compactRows: rowDensity === 'compact', statusMessage: `Track rows: ${rowDensity.toUpperCase()}` });
    persistFrom(get());
  },
  cycleRowDensity: () => {
    const cur = get().rowDensity;
    const next = DENSITY_ORDER[(DENSITY_ORDER.indexOf(cur) + 1) % DENSITY_ORDER.length];
    get().setRowDensity(next);
  },
  toggleMeterOrientation: () => {
    set((s) => ({
      meterOrientation: s.meterOrientation === 'horizontal' ? 'vertical' : 'horizontal',
    }));
    persistFrom(get());
  },
  setMeterDecay: (meterDecayDbPerSec) => {
    set({ meterDecayDbPerSec });
    persistFrom(get());
  },
  setMeterPeakHold: (meterPeakHoldSecs) => {
    set({ meterPeakHoldSecs });
    persistFrom(get());
  },
  toggleShowRmsOverlay: () => {
    set((s) => ({ showRmsOverlay: !s.showRmsOverlay }));
    persistFrom(get());
  },
  toggleCompactRows: () => {
    const next: RowDensity = get().rowDensity === 'compact' ? 'normal' : 'compact';
    get().setRowDensity(next);
  },
  toggleTakeBrowser: () => {
    set((s) => ({ takeBrowserOpen: !s.takeBrowserOpen }));
    persistFrom(get());
  },
  setTakeBrowserOpen: (takeBrowserOpen) => {
    set({ takeBrowserOpen });
    persistFrom(get());
  },
  setReportModalOpen: (reportModalOpen) => set({ reportModalOpen }),
  setShortcutsOpen: (shortcutsOpen) => set({ shortcutsOpen }),
  toggleShortcutsOpen: () => set((s) => ({ shortcutsOpen: !s.shortcutsOpen })),
  toggleGuestLock: () => set((s) => ({ guestLocked: !s.guestLocked })),
  setStatusMessage: (statusMessage) => set({ statusMessage }),
}));
