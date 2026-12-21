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

export interface TrackInfo {
  index: number;
  number: number;
  name: string;
  role: 'MIX' | 'ISO' | 'AUX';
  colorGroup: string;
  customColor?: string;
  hidden?: boolean;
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
  verified: boolean;
  trackNames: string[];
  /** Sample rate the take was actually recorded at (absent for legacy rows). */
  sampleRate?: number;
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

export interface MonitorState {
  outputMode: 'DEDICATED_OUT' | 'DVS_MONITOR' | 'HEADPHONE_MIX';
  source: 'MIX_LR' | 'SOLO' | 'PFL' | 'PLAYBACK';
  soloMode: SoloMode;
  dim: boolean;
  slateActive: boolean;
  privateLineActive: boolean;
  printSlateToIsos: boolean;
  mixLimiterEnabled: boolean;
  meterTap: MeterTap;
  levelPct: number;
}

export interface MeterFrame {
  timecode: string;
  framesRecorded: number;
  peaksDbfs: number[];
  rmsDbfs: number[];
  peakHoldDbfs: number[];
  clipped: boolean[];
  duganGrDb: number[];
  spectrumBins: number[];
  dpcPeakUs: number;
  dpcP99Us: number;
  dpcSeverity: 'GREEN' | 'AMBER' | 'RED';
  /** Desktop backend only: active timecode source label (e.g. `LTC IN 16`, `TOD (system clock)`). */
  tcSource?: string;
  tcLocked?: boolean;
  /** Desktop backend only: backend-raised health banners. */
  banners?: StatusBanner[];
  /** Desktop backend only: changes when backend state changed outside a UI command. */
  stateRev?: number;
}

export interface StatusBanner {
  id: string;
  severity: 'INFO' | 'WARNING' | 'CRITICAL' | 'TONE';
  code: string;
  message: string;
}

export interface FullStateSnapshot {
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
  tracks: TrackInfo[];
  takes: TakeEntry[];
  monitor: MonitorState;
  banners: StatusBanner[];
  dpcPeakUs: number;
  dpcP99Us: number;
  dpcSeverity: 'GREEN' | 'AMBER' | 'RED';
}

export interface ReportExportResult {
  format: ReportFormat;
  filename: string;
  filePath?: string | null;
  byteLen: number;
  preview: string;
}

export interface PreflightItem {
  id: string;
  label: string;
  status: 'Pass' | 'Warn' | 'Fail';
  detail: string;
  remediation?: string | null;
}

export interface PreflightReport {
  overall: 'Pass' | 'Warn' | 'Fail';
  items: PreflightItem[];
}

export interface ShowCueItem {
  id: string;
  title: string;
  bpm: number;
  ltcOffset: string;
  durationSec: number;
  markers: { id: string; label: string; sec: number }[];
}

export interface SamplePadItem {
  id: number;
  label: string;
  hotkey: string;
  color: string;
  loop: boolean;
  active: boolean;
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

export type RuntimeMode = 'portable' | 'installed' | 'strict_nda';

export interface RuntimeEnvInfo {
  version: string;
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
