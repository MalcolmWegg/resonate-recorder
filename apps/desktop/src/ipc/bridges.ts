import { invokeBridge } from './daemonClient';

export type RemoteKey =
  | 'record'
  | 'stop'
  | 'circle'
  | 'falseTake'
  | 'wildTrack'
  | 'slate'
  | 'privateLine'
  | 'tone'
  | 'clearSolos';
export type Pin = 'cts' | 'dsr' | 'dcd' | 'ri';

export interface MidiKey {
  on: {
    Note?: { channel: number; note: number };
    ControlChange?: { channel: number; controller: number };
  };
  key: RemoteKey;
}
export interface OscSettings {
  on: boolean;
  network: boolean;
  port: number;
  sendTo: string;
}
export interface MidiSettings {
  on: boolean;
  input: string | null;
  output: string | null;
  mackie: boolean;
  keys: MidiKey[];
}
export interface SerialSettings {
  on: boolean;
  port: string | null;
  baud: number;
  pins: Array<{ pin: Pin; key: RemoteKey }>;
}
export interface ReceiverSettings {
  maker: 'shure' | 'sennheiser';
  address: string;
  tracks: Array<number | null>;
}
export interface RadioChannel {
  name: string;
  frequencyMhz: number | null;
  rfDbm: number | null;
  antennas: string | null;
  linked: boolean | null;
  batteryPercent: number | null;
  batteryBars: number | null;
  batteryMinutes: number | null;
  muted: boolean | null;
}
export interface TrackRadio extends RadioChannel {
  track: number;
  batteryLow: boolean;
}
export interface ConsoleSettings {
  on: boolean;
  /** Of Mixing Station: `address` or `address:port`. */
  address: string;
  names: boolean;
  colors: boolean;
  /** The output port that goes to the recorder. `null` = channels in order. */
  port: number | null;
  /** The output of that port at input 1. */
  firstOutput: number;
  /** In order: the console channel at input 1. */
  first: number;
  deadLines: boolean;
  changes: boolean;
  followSolo: boolean;
  talkSlate: boolean;
  /** The mute groups that soft keys switch. 0 = none. */
  recGroup: number;
  circleGroup: number;
  falseGroup: number;
  wildGroup: number;
}
export type ConsoleKeyKind = 'rec' | 'circle' | 'falseTake' | 'wild';
export interface ConsolePatchLine {
  input: number;
  track: string;
  channel: number | null;
  name: string;
}
export interface ConsoleColor {
  track: number;
  color: string;
}
export interface BridgeSettings {
  console: ConsoleSettings;
  radio: { on: boolean; receivers: ReceiverSettings[] };
  osc: OscSettings;
  midi: MidiSettings;
  /** Timecode over MIDI, instead of the LTC input. */
  mtc: { on: boolean; input: string | null };
  serial: SerialSettings;
}
export interface Health {
  connected: boolean;
  problem: string | null;
  heard: string | null;
}
export interface Bridges {
  settings: BridgeSettings;
  status: {
    osc: Health;
    midi: Health;
    mtc: Health;
    serial: Health;
    radio: Array<{ health: Health; channels: Record<string, RadioChannel> }>;
    console: {
      health: Health;
      model: string | null;
      inputs: number;
      named: number;
      keys: Array<{ key: ConsoleKeyKind; group: number; problem: string | null }>;
      ports: Array<{ id: number; name: string; outputs: number }>;
      patch: ConsolePatchLine[];
    };
    learning: RemoteKey | null;
  };
  midiInputs: string[];
  midiOutputs: string[];
  serialPorts: string[];
  address: string | null;
}

export const cmdGetBridges = () => invokeBridge<Bridges>('get_bridges');
export const cmdGetRadio = () => invokeBridge<TrackRadio[]>('get_radio');
export const cmdGetConsoleColors = () => invokeBridge<ConsoleColor[]>('get_console_colors');
export const cmdTakeConsoleNames = () => invokeBridge<Bridges>('take_console_names');
export const cmdSetBridges = (settings: BridgeSettings) =>
  invokeBridge<Bridges>('set_bridges', { settings });
export const cmdLearnMidiKey = (key: RemoteKey | null) =>
  invokeBridge<Bridges>('learn_midi_key', { key });
export const cmdForgetMidiKey = (key: RemoteKey) =>
  invokeBridge<Bridges>('forget_midi_key', { key });
