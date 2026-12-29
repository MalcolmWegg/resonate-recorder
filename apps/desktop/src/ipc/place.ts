import { invokeBridge } from './daemonClient';

export interface PackFile {
  name: string;
  tc: string;
  secs: number;
  /** How many takes of the roll it belongs to. */
  takes: number;
  problem: string | null;
}

export interface PlacedTake {
  filename: string;
  tc: string;
  /** The packs that recorded meanwhile, and how much of the take each has, in percent. */
  packs: [string, number][];
  problem: string | null;
}

export interface PlacePlan {
  files: PackFile[];
  takes: PlacedTake[];
}

export interface PlaceWish {
  roll: string;
  folder: string;
  /** The clocks of the packs were this much ahead of the cart's. */
  aheadMs: number;
}

/** Which file belongs to which take. Nothing is written. */
export const cmdLookForPacks = (wish: PlaceWish) => invokeBridge<PlacePlan>('look_for_packs', { wish });

/** Writes new files into a new folder in `to`. Waits while a take rolls. */
export const cmdPlacePacks = (wish: PlaceWish, oneFile: boolean, to: string) =>
  invokeBridge<string>('place_packs', { wish, oneFile, to });
