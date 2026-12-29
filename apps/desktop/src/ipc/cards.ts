import { invokeBridge } from './daemonClient';

export interface CardInfo {
  id: string;
  label: string;
  at: string;
  fileSystem: string;
  freeGb: number;
  totalGb: number;
  minutesLeft: number;
  /** 1 or 2, if it belongs to a set. */
  set: number | null;
}

export type CardState = 'NONE' | 'READY' | 'BUSY' | 'FULL' | 'FAULT';

export interface CardSet {
  /** Empty for the first second after the start. */
  state: CardState | '';
  card: CardInfo | null;
  now: string | null;
  onCard: number;
  waiting: number;
  outdated: number;
  problems: string[];
  /** Takes are copied already while they roll. */
  live: boolean;
  speed: { writeMbS: number; readMbS: number; megabytes: number } | null;
  said: { ok: boolean; again: boolean; text: string } | null;
}

export interface Cards {
  /** Everything that is in and could be a card. */
  found: CardInfo[];
  sets: CardSet[];
}

export type CardOrder =
  | { do: 'use'; id: string }
  | { do: 'format'; id: string; name: string; typed: string }
  | { do: 'eject'; anyway: boolean }
  | { do: 'live'; on: boolean }
  | { do: 'copyAll' | 'again' | 'forget' | 'speed' | 'fullTest' };

/** null in the browser preview, which has no drives. */
export const cmdGetCards = () => invokeBridge<Cards>('get_cards');

/** The answer comes with `cmdGetCards`. */
export const cmdOrderCard = (set: number, order: CardOrder) =>
  invokeBridge<null>('order_card', { set, order });

/** What has to be typed before a card is formatted. The recorder asks for the same. */
export const formatPassword = (label: string) => `FORMAT ${label}`.trim();
