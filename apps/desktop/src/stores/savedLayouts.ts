import { create } from 'zustand';
import type { ActiveView } from '../ipc/types';
import { layoutOf, useLayoutStore, type PersistedLayout } from './layoutStore';
import { remember, remembered } from './remember';
import { useTracksStore } from './tracksStore';

const KEY = 'resonate.savedLayouts.v1';

/** How the screen looks: nothing in it changes what is recorded or heard. */
export interface SavedLayout {
  name: string;
  view: ActiveView;
  screen: PersistedLayout;
  armedOnly: boolean;
  order: number[];
  hidden: number[];
  pinned: number[];
}

interface SavedLayoutsState {
  list: SavedLayout[];
  /** A layout with this name is replaced. */
  save: (name: string) => void;
  recall: (name: string) => void;
  remove: (name: string) => void;
}

export const useSavedLayouts = create<SavedLayoutsState>((set, get) => {
  const keepList = (list: SavedLayout[]) => {
    remember(KEY, list);
    set({ list });
  };
  const tell = (msg: string) => useLayoutStore.getState().setStatusMessage(msg);
  return {
    list: remembered<SavedLayout[]>(KEY, []),
    save: (typed) => {
      const name = typed.trim();
      if (!name) return;
      const screen = useLayoutStore.getState();
      const { tracks, displayOrder, armedOnly } = useTracksStore.getState();
      const now: SavedLayout = {
        name,
        view: screen.activeView,
        screen: layoutOf(screen),
        armedOnly,
        order: displayOrder,
        hidden: tracks.filter((t) => t.hidden).map((t) => t.index),
        pinned: tracks.filter((t) => t.pinned).map((t) => t.index),
      };
      const { list } = get();
      const known = list.some((l) => l.name === name);
      keepList(known ? list.map((l) => (l.name === name ? now : l)) : [...list, now]);
      tell(`Layout ${name} saved`);
    },
    recall: (name) => {
      const found = get().list.find((l) => l.name === name);
      if (!found) return;
      const { tracks, setTrackView } = useTracksStore.getState();
      // Saved with another number of tracks: their order means nothing here.
      const order = found.order.length === tracks.length ? found.order : null;
      setTrackView({ order, hidden: found.hidden, pinned: found.pinned });
      useTracksStore.setState({ armedOnly: found.armedOnly });
      useLayoutStore.getState().setLayout(found.screen);
      useLayoutStore.getState().setActiveView(found.view);
      tell(`Layout ${name}`);
    },
    remove: (name) => keepList(get().list.filter((l) => l.name !== name)),
  };
});
