const SIDES_PREFS_KEY = 'resonate.sides.v1';

export interface SidesPrefs {
  sidesDrawerOpen?: boolean;
  sidesZoomPct?: number;
}

export function loadSidesPrefs(): SidesPrefs {
  if (typeof window === 'undefined' || !window.localStorage) return {};
  try {
    const raw = window.localStorage.getItem(SIDES_PREFS_KEY);
    return raw ? (JSON.parse(raw) as SidesPrefs) : {};
  } catch {
    return {};
  }
}

export function saveSidesPrefs(sidesDrawerOpen: boolean, sidesZoomPct: number): void {
  if (typeof window === 'undefined' || !window.localStorage) return;
  try {
    window.localStorage.setItem(SIDES_PREFS_KEY, JSON.stringify({ sidesDrawerOpen, sidesZoomPct }));
  } catch {
    // ignore storage quota errors
  }
}
