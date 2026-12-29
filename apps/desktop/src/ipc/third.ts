import { invokeBridge } from './daemonClient';

export interface ThirdDrive {
  /** Empty for the first second after the start. */
  state: '' | 'OFF' | 'READY' | 'BUSY' | 'AWAY' | 'FULL' | 'FAULT';
  /** The folder that was chosen, and the one in it that is the copy. */
  dir: string;
  at: string;
  freeGb: number;
  totalGb: number;
  onIt: number;
  waiting: number;
  now: string | null;
  problems: string[];
  sameDrive: boolean;
  said: { ok: boolean; again: boolean; text: string } | null;
}

export type ThirdOrder = { do: 'use'; dir: string } | { do: 'off' | 'again' | 'eject' };

/** null in the browser preview, which has no drives. */
export const cmdGetThird = () => invokeBridge<ThirdDrive>('get_third');

/** The answer comes with `cmdGetThird`. */
export const cmdOrderThird = (order: ThirdOrder) => invokeBridge<null>('order_third', { order });
