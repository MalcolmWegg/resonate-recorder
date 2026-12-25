import { invokeBridge } from './daemonClient';

export interface StrictNda {
  on: boolean;
  /** The windows were opened before it was turned on. */
  restartDue: boolean;
  /** The recordings themselves are on this computer. */
  onThisComputer: boolean;
  /** Where the settings of the show are kept while it is on. */
  folder: string;
}

export const cmdGetStrictNda = () => invokeBridge<StrictNda>('get_strict_nda');
export const cmdSetStrictNda = (on: boolean) => invokeBridge<StrictNda>('set_strict_nda', { on });
