import { create } from 'zustand';

interface TakeSelectionState {
  /** The take list shows boxes to tick. */
  selecting: boolean;
  chosen: ReadonlySet<string>;
  last: string | null;
  start: (first?: string) => void;
  stop: () => void;
  toggle: (id: string) => void;
  /** From the last one ticked to this one, in the order of the list. */
  extendTo: (id: string, shown: string[]) => void;
  chooseAll: (shown: string[]) => void;
}

const nothing = { chosen: new Set<string>(), last: null };

export const useTakeSelection = create<TakeSelectionState>((set) => ({
  selecting: false,
  ...nothing,
  start: (first) =>
    set({ selecting: true, chosen: new Set(first ? [first] : []), last: first ?? null }),
  stop: () => set({ selecting: false, ...nothing }),
  toggle: (id) =>
    set((s) => {
      const chosen = new Set(s.chosen);
      if (!chosen.delete(id)) chosen.add(id);
      return { chosen, last: id };
    }),
  extendTo: (id, shown) =>
    set((s) => {
      const [a, b] = [shown.indexOf(s.last ?? id), shown.indexOf(id)];
      const from = a < 0 ? b : a;
      const range = shown.slice(Math.min(from, b), Math.max(from, b) + 1);
      return { chosen: new Set([...s.chosen, ...range]), last: id };
    }),
  chooseAll: (shown) => set({ chosen: new Set(shown), last: null }),
}));
