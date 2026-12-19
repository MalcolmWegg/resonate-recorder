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

const SIDES_MARKUP_KEY = 'resonate.sides.markup.v1';

export function loadSidesMarkup<T>(): Record<string, T[]> {
  if (typeof window === 'undefined' || !window.localStorage) return {};
  try {
    const raw = window.localStorage.getItem(SIDES_MARKUP_KEY);
    return raw ? (JSON.parse(raw) as Record<string, T[]>) : {};
  } catch {
    return {};
  }
}

export function saveSidesMarkup<T>(data: Record<string, T[]>): void {
  if (typeof window === 'undefined' || !window.localStorage) return;
  try {
    window.localStorage.setItem(SIDES_MARKUP_KEY, JSON.stringify(data));
  } catch {
    // ignore storage quota errors
  }
}
