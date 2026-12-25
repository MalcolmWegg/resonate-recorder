import { invokeBridge } from './daemonClient';

export interface TwoPrograms {
  /** It runs that way now. */
  running: boolean;
  /** It will after the next start. */
  wanted: boolean;
}

export const cmdGetTwoPrograms = () => invokeBridge<TwoPrograms>('get_two_programs');
export const cmdSetTwoPrograms = (enabled: boolean) =>
  invokeBridge<TwoPrograms>('set_two_programs', { enabled });
