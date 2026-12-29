import { invokeBridge } from './daemonClient';

export interface SnapshotTrack {
  name: string;
  armed: boolean;
  /** -1 = unpatched. */
  inputSource: number;
  [other: string]: unknown;
}
/** The recorder's own record of the tracks. The screens only keep it. */
export interface CartSnapshot {
  tracks: SnapshotTrack[];
  sends: unknown[];
}
/** What a recall leaves alone. */
export interface RecallSafe {
  names: boolean;
  inputs: boolean;
  sound: boolean;
  tracks: number[];
}

export const cmdGetSnapshot = () => invokeBridge<CartSnapshot>('get_snapshot');
export const cmdRecallSnapshot = (snapshot: CartSnapshot, safe: RecallSafe) =>
  invokeBridge<{ before: CartSnapshot; left: string[] }>('recall_snapshot', { snapshot, safe });
