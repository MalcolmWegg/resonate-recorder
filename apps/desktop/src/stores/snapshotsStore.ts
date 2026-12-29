import { create } from 'zustand';
import { flushBackendSync, refreshFromBackend } from '../ipc/backendSync';
import { cmdGetSnapshot, cmdRecallSnapshot } from '../ipc/snapshots';
import type { CartSnapshot, RecallSafe } from '../ipc/snapshots';
import { remember, remembered } from './remember';

const LIST = 'resonate.snapshots.v1';
const SAFE = 'resonate.recallSafe.v1';
const NOTHING_SAFE: RecallSafe = { names: false, inputs: false, sound: false, tracks: [] };

export interface NamedSnapshot {
  name: string;
  cart: CartSnapshot;
}

interface SnapshotsStore {
  list: NamedSnapshot[];
  safe: RecallSafe;
  /** How the cart was before the last recall. */
  undo: CartSnapshot | null;
  said: { ok: boolean; text: string } | null;
  save: (name: string) => Promise<void>;
  remove: (name: string) => void;
  setSafe: (change: Partial<RecallSafe>) => void;
  recall: (name: string) => Promise<void>;
  undoRecall: () => Promise<void>;
}

const loaded = () => {
  const l = remembered<unknown>(LIST, []);
  return Array.isArray(l) ? (l as NamedSnapshot[]).filter((s) => s?.name && Array.isArray(s.cart?.tracks)) : [];
};
const text = (e: unknown) => (e instanceof Error ? e.message : String(e));

export const useSnapshotsStore = create<SnapshotsStore>((set, get) => {
  const keepList = (list: NamedSnapshot[]) => {
    set({ list });
    remember(LIST, list);
  };
  const bringBack = async (cart: CartSnapshot, safe: RecallSafe, done: string, undoable: boolean) => {
    try {
      // What was typed last has to be in the recorder before it is asked how it was.
      await flushBackendSync();
      const r = await cmdRecallSnapshot(cart, safe);
      if (!r) return;
      set({ undo: undoable ? r.before : null, said: { ok: r.left.length === 0, text: [done, ...r.left].join('. ') } });
      await refreshFromBackend();
    } catch (e) {
      set({ said: { ok: false, text: text(e) } });
    }
  };
  return {
    list: loaded(),
    safe: { ...NOTHING_SAFE, ...remembered<Partial<RecallSafe>>(SAFE, {}) },
    undo: null,
    said: null,
    save: async (typed) => {
      const name = typed.trim();
      if (!name) return;
      try {
        await flushBackendSync();
        const cart = await cmdGetSnapshot();
        if (!cart) return;
        const { list } = get();
        const at = list.findIndex((s) => s.name === name);
        keepList(at < 0 ? [...list, { name, cart }] : list.map((s, i) => (i === at ? { name, cart } : s)));
        set({ said: { ok: true, text: `${name} saved` } });
      } catch (e) {
        set({ said: { ok: false, text: text(e) } });
      }
    },
    remove: (name) => keepList(get().list.filter((s) => s.name !== name)),
    setSafe: (change) => {
      const safe = { ...get().safe, ...change };
      set({ safe });
      remember(SAFE, safe);
    },
    recall: async (name) => {
      const found = get().list.find((s) => s.name === name);
      if (found) await bringBack(found.cart, get().safe, `${name} recalled`, true);
    },
    undoRecall: async () => {
      const { undo } = get();
      if (undo) await bringBack(undo, NOTHING_SAFE, 'The tracks are as before the recall', false);
    },
  };
});
