import { onKept } from './kept';
import { remember, remembered } from './remember';

const SIDES_PREFS_KEY = 'resonate.sides.v1';
const SIDES_MARKUP_KEY = 'resonate.sides.markup.v1';

export interface SidesPrefs {
  sidesDrawerOpen?: boolean;
  sidesZoomPct?: number;
}

export const loadSidesPrefs = (): SidesPrefs => remembered(SIDES_PREFS_KEY, {});

export const saveSidesPrefs = (sidesDrawerOpen: boolean, sidesZoomPct: number): void =>
  remember(SIDES_PREFS_KEY, { sidesDrawerOpen, sidesZoomPct });

export const loadSidesMarkup = <T>(): Record<string, T[]> => remembered(SIDES_MARKUP_KEY, {});

/** Another window drew or erased something. */
export const onSidesMarkup = (tell: () => void): (() => void) => onKept(SIDES_MARKUP_KEY, tell);

export const saveSidesMarkup = <T>(data: Record<string, T[]>): void => remember(SIDES_MARKUP_KEY, data);
