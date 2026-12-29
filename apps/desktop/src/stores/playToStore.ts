import { create } from 'zustand';
import { invokeBridge } from '../ipc/daemonClient';

/** Outputs count from 1. */
export interface PlayTo {
  /** The headphones, the mix on two outputs, or each track on its own output. */
  takes: 'headphones' | 'pair' | 'tracks';
  takesPair: number;
  /** The output for a track from input 1. The others follow in order. */
  firstTrack: number;
  /** Songs and pads go to outputs of the cart, not to this computer. */
  songs: boolean;
  songsPair: number;
  /** 0 = together with the song. */
  click: number;
  thumper: number;
  /** The timecode of the song. 0 = none. */
  songTc: number;
}

interface PlayToDto {
  settings: PlayTo;
  /** Of the interface. 0 while HW OUT is off. */
  outputs: number;
  /** Why something would not be heard now. */
  problem: string | null;
}

interface PlayToState {
  dto: PlayToDto | null;
  error: string | null;
  look: () => Promise<void>;
  change: (part: Partial<PlayTo>) => Promise<void>;
}

/** Counts the orders: an older answer does not undo a newer choice. */
let turn = 0;

export const usePlayToStore = create<PlayToState>((set, get) => ({
  dto: null,
  error: null,
  look: async () => {
    const mine = turn;
    const dto = await invokeBridge<PlayToDto>('get_play_to').catch(() => null);
    if (dto?.settings && mine === turn) set({ dto });
  },
  change: async (part) => {
    const before = get().dto;
    if (!before) return;
    turn += 1;
    const mine = turn;
    const settings = { ...before.settings, ...part };
    set({ dto: { ...before, settings }, error: null });
    try {
      const dto = await invokeBridge<PlayToDto>('set_play_to', { settings });
      if (dto && mine === turn) set({ dto });
    } catch (e) {
      if (mine === turn) set({ dto: before, error: `NOT CHANGED: ${String(e)}` });
    }
  },
}));

/** Songs, pads, click and thumper go to the cart's outputs. */
export const songsOnCart = (): boolean => usePlayToStore.getState().dto?.settings.songs ?? false;
