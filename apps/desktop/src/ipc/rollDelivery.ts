import { invokeBridge } from './daemonClient';

export interface RollDrive {
  label: 'MAIN' | 'BACKUP';
  /** When its checksum list was written. null = it has none. */
  listedAtMs: number | null;
}

export interface RollState {
  roll: string;
  takes: number;
  withoutBackup: number;
  waiting: boolean;
  drives: RollDrive[];
}

export interface RollDelivery {
  /** What the recorder is doing at this moment. */
  now: string | null;
  rolls: RollState[];
}

/** null in the browser preview, which has no drives. */
export const cmdGetRollDelivery = () => invokeBridge<RollDelivery>('get_roll_delivery');

export const cmdWriteRollLists = (roll: string) => invokeBridge<null>('write_roll_lists', { roll });

export interface EjectResult {
  /** false: the roll has a problem, and the drive goes only if it is asked for again. */
  ejected: boolean;
  text: string;
}

/** `anyway`: in spite of a problem that was shown. */
export const cmdEjectDrive = (drive: 'MAIN' | 'BACKUP', anyway: boolean) =>
  invokeBridge<EjectResult>('eject_drive', { drive, anyway });

export const cmdPickPackFolder = () =>
  invokeBridge<string | null>('pick_folder', { title: 'Where should the wrap pack go?' });

/** The roll, its reports and checksums in one folder. Waits while a take rolls. */
export const cmdMakeWrapPack = (roll: string, folder: string, mono: boolean) =>
  invokeBridge<string>('make_wrap_pack', { roll, folder, mono });

export const cmdCancelWrapPack = () => invokeBridge<null>('cancel_wrap_pack');
