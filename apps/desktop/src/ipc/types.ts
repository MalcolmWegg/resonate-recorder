import type { DpcSeverity } from './meterTypes';
import type { TcReadout, TcSettingsFields } from './tcTypes';
export type { MeterFrame } from './meterTypes';

/** Track input sentinel: crosspoint link broken, track receives no hardware input. */
export const UNPATCHED_INPUT = -1;

export type TransportState = 'idle' | 'pre_roll' | 'recording';
export type ActiveView = 'cart' | 'mixer' | 'sides' | 'patchbay' | 'playback' | 'reports' | 'settings';
export type ThemeMode = 'dark' | 'sun';
export type UiScale = 85 | 100 | 115 | 130;
export type RowDensity = 'compact' | 'normal' | 'large';
export type DuganMode = 'AUTO' | 'MANUAL' | 'OFF';
export type MeterTap = 'PRE_FADER' | 'POST_FADER';
export type SoloMode = 'EXCLUSIVE' | 'ADDITIVE';
export type ReportFormat = 'PDF' | 'CSV' | 'ALE' | 'RPP';

export type { AutoRollPhase, TcAction, TcMode, UbitsConfig } from './tcTypes';

export interface TrackInfo {
  index: number;
  number: number;
  name: string;
  role: 'MIX' | 'ISO' | 'AUX';
  colorGroup: string;
  customColor?: string;
  hidden?: boolean;
  /** Always at the top of the list, also when the others are scrolled. */
  pinned?: boolean;
  hpfHz?: number;
  phaseInvert?: boolean;
  armed: boolean;
  solo: boolean;
  pfl: boolean;
  mute: boolean;
  stereoLinkedNext: boolean;
  gainDb: number;
  pan: number;
  duganMode: DuganMode;
  duganWeightDb: number;
  duganGrDb: number;
  /** Hardware input channel (0-based); `UNPATCHED_INPUT` (-1) = no input routed (silent). */
  inputSource: number;
  ltcChannel: boolean;
  /** Records SLATE and nothing else. It is patched to the talkback mic. */
  slate?: boolean;
}

export interface TakeEntry {
  id: string;
  scene: string;
  take: number;
  roll: string;
  tcStart: string;
  durationSecs: number;
  durationTc: string;
  trackCount: number;
  circled: boolean;
  wildTrack: boolean;
  falseTake: boolean;
  notes: string;
  filename: string;
  filePath?: string | null;
  /** The primary file exists on disk (not a checksum claim). */
  verified: boolean;
  trackNames: string[];
  /** Sample rate the take was actually recorded at (absent for legacy rows). */
  sampleRate?: number;
  /** SHA-256 of the primary file, once read-back verification has finished. */
  sha256?: string | null;
  /** true = backup copy hashed identical; false = mirror missing/different; null = not checked yet. */
  mirrorVerified?: boolean | null;
  backupPath?: string | null;
}

export interface DriveInfo {
  id: string;
  role: 'PRIMARY' | 'BACKUP' | 'ARCHIVE';
  label: string;
  path: string;
  volumeGuid: string;
  freeGb: number;
  remainingHhmm: string;
  status: 'OK' | 'WARN' | 'FAULT' | 'EJECTED';
  queuePct: number;
  verifiedCount: number;
}

/** null = a computer without a battery. */
export interface PowerInfo {
  onBattery: boolean;
  percent: number | null;
  minutesLeft: number | null;
}

export interface MonitorState {
  outputMode: 'DEDICATED_OUT' | 'DVS_MONITOR' | 'HEADPHONE_MIX';
  source: 'MIX_LR' | 'SOLO' | 'PFL' | 'PLAYBACK';
  soloMode: SoloMode;
  dim: boolean;
  slateActive: boolean;
  privateLineActive: boolean;
  mixLimiterEnabled: boolean;
  meterTap: MeterTap;
  levelPct: number;
}

export interface StatusBanner {
  id: string;
  severity: 'INFO' | 'WARNING' | 'CRITICAL' | 'TONE';
  code: string;
  message: string;
}

export interface FullStateSnapshot extends TcReadout, TcSettingsFields {
  project: string;
  roll: string;
  scene: string;
  take: number;
  notes: string;
  fps: string;
  sampleRate: number;
  bitDepth: number;
  preRollSecs: number;
  transport: TransportState;
  timecode: string;
  tcSource: string;
  tcLocked: boolean;
  toneActive: boolean;
  holdToneOnRec: boolean;
  wildArmed: boolean;
  prepMode: boolean;
  drives: DriveInfo[];
  power?: PowerInfo | null;
  tracks: TrackInfo[];
  takes: TakeEntry[];
  monitor: MonitorState;
  banners: StatusBanner[];
  dpcPeakUs: number;
  dpcP99Us: number;
  dpcSeverity: DpcSeverity;
  /** Another value: the recording drive has brought another show (STRICT NDA). */
  showRev?: number;
}

export interface ReportExportResult {
  format: ReportFormat;
  filename: string;
  filePath?: string | null;
  byteLen: number;
  preview: string;
  notSaved?: string | null;
}

export interface PreflightItem {
  id: string;
  label: string;
  status: PreflightStatus;
  detail: string;
  remediation?: string | null;
}

/** `Unknown` = could not be measured on this machine / without a live audio stream. */
export type PreflightStatus = 'Pass' | 'Warn' | 'Fail' | 'Unknown';

export interface PreflightReport {
  overall: PreflightStatus;
  items: PreflightItem[];
}

export interface ShowCueItem {
  id: string;
  title: string;
  /** Detected or tapped tempo; null when no clear beat was found and none was entered. */
  bpm: number | null;
  /** The timecode at the start of the song. */
  ltcOffset: string;
  /** Where beat 1 of a bar is. */
  beatOffsetSec?: number;
  /** When it is started and stopped by hand. */
  fadeInSec?: number;
  fadeOutSec?: number;
  durationSec: number;
  markers: { id: string; label: string; sec: number }[];
  /** Real waveform peaks (0..1) decoded from the cue file. */
  peaks: number[];
  /** The copy the recorder keeps of it (`songFiles.ts`). */
  file?: string;
}

export interface SamplePadItem {
  id: number;
  label: string;
  color: string;
  loop: boolean;
  active: boolean;
  /** The copy the recorder keeps of it (`songFiles.ts`). */
  file?: string;
}

export interface ResonateProfile {
  version: string;
  theme: ThemeMode;
  uiScale: UiScale;
  tcFontSize: 48 | 64;
  meterOrientation: 'horizontal' | 'vertical';
  noteBank: string[];
  trackTemplates: { name: string; trackNames: string[] }[];
  soloMode: SoloMode;
  meterTap: MeterTap;
}

export type RuntimeMode = 'portable' | 'installed';

export interface RuntimeEnvInfo {
  version: string;
  build?: string | null;
  mode: RuntimeMode;
  usesAppdata: boolean;
  dataDir: string;
  modelsDir: string;
  portableFlagPath: string;
  zeroTelemetry: boolean;
}

export interface WhisperModelItem {
  id: string;
  filename: string;
  filePath?: string | null;
  displayName: string;
  language: string;
  approxMb: number;
  recommendedDefault: boolean;
  description: string;
  downloadUrl: string;
  installed: boolean;
  localPath: string;
  actualBytes: number;
  sha256: string | null;
}

export type UpdateStatusKind =
  | 'idle'
  | 'checking'
  | 'up_to_date'
  | 'update_available'
  | 'offline_skipped'
  | 'disabled';

export interface UpdateStatusInfo {
  status: UpdateStatusKind;
  currentVersion: string;
  latestVersion: string | null;
  /** Name of the newer build. */
  tag?: string | null;
  /** Size of its installer, when this copy can install it by itself. */
  installBytes?: number | null;
  releaseUrl: string | null;
  notesSummary: string | null;
  message: string;
}

export interface AudioDeviceInfo {
  id: string;
  name: string;
  channels: number;
  sampleRate: number;
  isDefault: boolean;
  backend: string;
}

export interface AudioDeviceList {
  inputs: AudioDeviceInfo[];
  outputs: AudioDeviceInfo[];
  activeInput: string;
  activeOutput: string;
  liveActive: boolean;
  statusMessage: string;
  /** Why some ASIO drivers are not in the lists. */
  asioProblems?: string[];
}

export interface StoragePaths {
  primaryDir: string;
  backupDir: string | null;
}

export interface PlaybackStatus {
  playing: boolean;
  filePath: string | null;
  offsetSecs: number;
  durationSecs: number;
  message: string;
}

export interface StoragePathsInfo {
  primaryDir: string;
  backupDir: string | null;
}

export interface PlaybackStatusInfo {
  playing: boolean;
  filePath: string | null;
  offsetSecs: number;
  durationSecs: number;
  message: string;
}
