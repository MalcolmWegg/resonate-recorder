import { create } from 'zustand';
import { cmdGetCards, cmdOrderCard } from '../ipc/cards';
import type { CardOrder, Cards } from '../ipc/cards';

interface CardsStoreState {
  cards: Cards | null;
  /** Why the recorder refused the last order, by set. */
  refused: Record<number, string>;
  look: () => Promise<void>;
  order: (set: number, order: CardOrder) => Promise<void>;
}

export const useCardsStore = create<CardsStoreState>((set, get) => ({
  cards: null,
  refused: {},
  look: async () => {
    const cards = await cmdGetCards().catch(() => null);
    // The same as before: nothing has to be drawn again.
    if (cards && JSON.stringify(cards) !== JSON.stringify(get().cards)) set({ cards });
  },
  order: async (n, order) => {
    const why = await cmdOrderCard(n, order).then(
      () => '',
      (e) => (e instanceof Error ? e.message : String(e)),
    );
    set({ refused: { ...get().refused, [n]: why } });
    await get().look();
  },
}));
