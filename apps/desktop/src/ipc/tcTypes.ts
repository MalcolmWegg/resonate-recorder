export type TcMode = 'follow_ltc' | 'jam_once' | 'time_of_day' | 'free_run' | 'rec_run';

export interface UbitsConfig {
  /** `auto` = copy from LTC, or the shoot date when LTC carries none. */
  source: 'auto' | 'date' | 'roll' | 'custom';
  dateFormat: 'mmddyy' | 'ddmmyy' | 'yymmdd';
  /** Two hex digits after the date. */
  dateSuffix: string;
  /** Eight hex digits. */
  custom: string;
}

export type TcAction =
  | { kind: 'set'; tc: string }
  | { kind: 'set_to_now' }
  | { kind: 'nudge'; frames: number }
  | { kind: 'jam' };

/** Desktop backend only. */
export interface TcReadout {
  /** Badge text: `TC LOCKED`, `JAMMED`, `LTC LOST`, ... */
  tcStatus?: string;
  /** User bits being stamped right now, e.g. `12 22 26 00`. */
  userBits?: string;
}

/** What AUTO-ROLL is doing. */
export type AutoRollPhase =
  | 'off'
  | 'armed'
  | 'no_input'
  | 'runs_already'
  | 'rolling'
  | 'stopping'
  | 'by_hand';

export interface TcSettingsFields {
  autoRoll?: AutoRollPhase;
  tcMode?: TcMode;
  ubitsConfig?: UbitsConfig;
}
