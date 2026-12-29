import { create } from 'zustand';
import { cmdGetThird, cmdOrderThird, type ThirdDrive, type ThirdOrder } from '../ipc/third';

interface ThirdStoreState {
  third: ThirdDrive | null;
  /** Why the recorder refused the last order. */
  refused: string;
  look: () => Promise<void>;
  order: (order: ThirdOrder) => Promise<void>;
}

export const useThirdStore = create<ThirdStoreState>((set, get) => ({
  third: null,
  refused: '',
  look: async () => {
    const third = await cmdGetThird().catch(() => null);
    // The same as before: nothing has to be drawn again.
    if (third && JSON.stringify(third) !== JSON.stringify(get().third)) set({ third });
  },
  order: async (order) => {
    const refused = await cmdOrderThird(order).then(
      () => '',
      (e) => (e instanceof Error ? e.message : String(e)),
    );
    set({ refused });
    await get().look();
  },
}));
