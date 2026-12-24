export type RfBrandKind =
  | 'shure_axient'
  | 'sound_devices_a20'
  | 'wisycom'
  | 'lectrosonics'
  | 'sennheiser_ew_dx';

export interface RfOverlayInfo {
  brand: RfBrandKind;
  receiverId: string;
  rxChannel: number;
  mappedTrack: number;
  txName: string;
  frequencyMhz: number;
  rfLevelDbm: number;
  rfPercent: number;
  batteryPercent: number;
  batteryMinutesRemaining: number | null;
  rfDropout: boolean;
  lowBatteryAlert: boolean;
}

export type QcIssueKind =
  | 'rf_dropout'
  | 'rf_squelch_hit'
  | 'wind_rumble'
  | 'hum_60hz'
  | 'hum_120hz'
  | 'phase_cancellation';

export interface QcMarkerItem {
  id: string;
  timecode: string;
  offsetSec: number;
  channelIndex: number;
  channelName: string;
  kind: QcIssueKind;
  badge: string;
  severity: 'warn' | 'critical';
  detail: string;
}

export interface TranscriptSegmentItem {
  startSec: number;
  endSec: number;
  timecode: string;
  text: string;
  confidence: number;
  /** Absent when only the time of the whole phrase is known. */
  words?: { startSec: number; endSec: number; text: string; timecode?: string }[];
}

/** `transcript-ready` payload from the post-take Whisper worker. */
export interface WorkerTranscriptEvent {
  takeId: string;
  roll: string;
  scene: string;
  take: number;
  text: string;
  modelId: string;
  segments: TranscriptSegmentItem[];
}

export interface TakeTranscriptItem {
  takeId: string;
  roll: string;
  scene: string;
  take: number;
  modelId: string;
  language: string;
  segments: TranscriptSegmentItem[];
}

export interface TranscriptHitItem {
  takeId: string;
  roll: string;
  scene: string;
  take: number;
  timecode: string;
  startSec: number;
  snippet: string;
}

export interface LineTakeLinkItem {
  takeId: string;
  takeLabel: string;
  timecode: string;
  offsetSec: number;
}

export interface SidesDialogueBlock {
  character: string;
  parenthetical?: string;
  lines: string[];
  revised: boolean;
  takeLinks: LineTakeLinkItem[];
}

export interface SidesElementItem {
  id: string;
  kind: 'action' | 'dialogue' | 'dual_dialogue';
  text?: string;
  block?: SidesDialogueBlock;
  left?: SidesDialogueBlock;
  right?: SidesDialogueBlock;
  revised: boolean;
}

export interface SidesSceneItem {
  sceneNumber: string;
  heading: string;
  revised: boolean;
  elements: SidesElementItem[];
}

export interface SidesDocumentItem {
  title: string;
  revisionColor: string;
  twoUpDetected: boolean;
  watermarksStripped: number;
  rawPdfAvailable: boolean;
  scenes: SidesSceneItem[];
}

export interface PinnedCueItem {
  id: string;
  sceneNumber: string;
  elementId: string;
  text: string;
  color: string;
  author: string;
  /** Speaker + first words of the line, used to keep the cue on its line across revisions. */
  anchorText?: string;
}

export interface TimeMachineState {
  armed: boolean;
  capacityMins: 5 | 10 | 15;
  bufferedSecs: number;
  captureWindowSecs: 30 | 120 | 300;
  lastSavedMessage: string | null;
}
