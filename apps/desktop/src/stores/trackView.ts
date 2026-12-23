import type { TrackInfo } from '../ipc/types';
import { remember, remembered } from './remember';

/** How this computer shows the tracks: order, colours, hidden ones. The recorder knows none of it. */
const ORDER_KEY = 'resonate.trackDisplayOrder.v1';
const COLOR_KEY = 'resonate.trackColors.v1';
const HIDDEN_KEY = 'resonate.hiddenTracks.v1';

export function savedOrder(count: number): number[] {
  const order = remembered<unknown>(ORDER_KEY, null);
  if (Array.isArray(order) && order.length === count) return order as number[];
  return Array.from({ length: count }, (_, i) => i);
}

export function saveOrder(order: number[]): void {
  remember(ORDER_KEY, order);
}

export function saveView(tracks: TrackInfo[]): void {
  const coloured = tracks.filter((t) => t.customColor).map((t) => [t.index, t.customColor]);
  remember(COLOR_KEY, Object.fromEntries(coloured));
  remember(HIDDEN_KEY, tracks.filter((t) => t.hidden).map((t) => t.index));
}

/** Put colours and hidden marks back on tracks that come from the recorder. */
export function withView(tracks: TrackInfo[]): TrackInfo[] {
  const colours = remembered<Record<number, string>>(COLOR_KEY, {});
  const hidden = remembered<number[]>(HIDDEN_KEY, []);
  return tracks.map((t) => ({
    ...t,
    customColor: colours[t.index] ?? t.customColor,
    hidden: hidden.includes(t.index),
  }));
}
