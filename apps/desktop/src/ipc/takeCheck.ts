import { invokeBridge } from './daemonClient';

export type CheckWhen = 'off' | 'after' | 'rolling';
export interface CheckFound {
  track: number;
  name: string;
  kind: 'CLIP' | 'DROPOUT' | 'LOST' | 'RUMBLE' | 'HUM' | 'REVERSED';
  detail: string;
  sec: number;
  lengthSecs: number;
  tc: string;
}
export interface CheckReport {
  /** Empty while the take rolls. */
  takeId: string;
  done: boolean;
  failed: string | null;
  readSecs: number;
  found: CheckFound[];
  more: number;
  loudest: string;
}
export interface TakeCheck {
  when: CheckWhen;
  /** The one that is being read, or that rolls. */
  now: CheckReport | null;
  /** Of the take that was asked about. */
  report: CheckReport | null;
  /** Of the newest take, if it has one. */
  latest: CheckReport | null;
  waiting: boolean;
}

export const cmdGetTakeCheck = (takeId: string | null) => invokeBridge<TakeCheck>('get_take_check', { takeId });
export const cmdCheckTake = (takeId: string) => invokeBridge<void>('check_take', { takeId });
export const cmdSetTakeCheck = (when: CheckWhen) => invokeBridge<void>('set_take_check', { when });
