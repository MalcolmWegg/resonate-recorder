import { invokeBridge } from './daemonClient';
import type { RustCallSheetResultDto, RustSidesDocDto } from './intelligenceAdapters';
import type {
  AudioDeviceList,
  PlaybackStatus,
  StoragePaths,
  FullStateSnapshot,
  PreflightReport,
  TestMinuteState,
  ReportExportResult,
  ReportFormat,
  RuntimeEnvInfo,
  TcAction,
  TcMode,
  UbitsConfig,
  UpdateStatusInfo,
  WhisperModelItem,
} from './types';

export const cmdGetFullState = () => invokeBridge<FullStateSnapshot>('get_full_state');
export const cmdStartRecord = () => invokeBridge<FullStateSnapshot>('start_record');
export const cmdStopRecord = () => invokeBridge<FullStateSnapshot>('stop_record');
export const cmdMarkFalseTake = () => invokeBridge<FullStateSnapshot>('mark_false_take');
export const cmdStepScene = (mode: 'prev' | 'letter' | 'number') =>
  invokeBridge<FullStateSnapshot>('step_scene', { mode });
export const cmdSetSlate = (payload: {
  scene?: string;
  take?: number;
  roll?: string;
  notes?: string;
  wildArmed?: boolean;
}) => invokeBridge<FullStateSnapshot>('set_slate', payload);
export const cmdSetProject = (name: string) => invokeBridge<string>('set_project', { name });
export const cmdSetTrackArm = (index: number, armed: boolean) =>
  invokeBridge<FullStateSnapshot>('set_track_arm', { index, armed });
export const cmdSyncTracks = (armed: boolean[], solo: boolean[], pfl: boolean[]) =>
  invokeBridge<FullStateSnapshot>('sync_tracks', { armed, solo, pfl });
export const cmdSetTrackSolo = (index: number, additive: boolean) =>
  invokeBridge<FullStateSnapshot>('set_track_solo', { index, additive });
/** One track's clip latch, or all of them. */
export const cmdClearAllClips = (channel?: number) =>
  invokeBridge<void>('clear_all_clips', { channel: channel ?? null });
export const cmdToggleTone = () => invokeBridge<FullStateSnapshot>('toggle_tone');
export const cmdRequestUiClose = () => invokeBridge<boolean>('request_ui_close');
export const cmdExportReport = (format: ReportFormat, roll: string) =>
  invokeBridge<ReportExportResult>('export_report', { format: format.toLowerCase(), roll });
export const cmdRunPreflight = () => invokeBridge<PreflightReport>('run_preflight_audit');
export const cmdStartTestMinute = () => invokeBridge<TestMinuteState>('start_test_minute');
export const cmdGetTestMinute = () => invokeBridge<TestMinuteState>('get_test_minute');
export const cmdStopTestMinute = () => invokeBridge<TestMinuteState>('stop_test_minute');

export const cmdGetRuntimeEnv = () => invokeBridge<RuntimeEnvInfo>('get_runtime_env');
export const cmdCheckForUpdates = (enabled: boolean, endpointUrl?: string) =>
  invokeBridge<UpdateStatusInfo>('check_for_updates', { enabled, endpointUrl });
export const cmdOpenReleasePage = (url: string) => invokeBridge<void>('open_release_page', { url });
/** Downloads and checks the build `tag`, starts its installer and closes the app. */
export const cmdInstallUpdate = (tag: string) => invokeBridge<void>('install_update', { tag });
export const cmdGetWhisperModels = () => invokeBridge<WhisperModelItem[]>('get_whisper_models');
export const cmdInstallWhisperModel = (payload: {
  modelId: string;
  customUrl?: string;
  expectedSha256?: string;
}) => invokeBridge<WhisperModelItem>('install_whisper_model', payload);
export const cmdDeleteWhisperModel = (modelId: string) =>
  invokeBridge<boolean>('delete_whisper_model', { modelId });

export const cmdListAudioDevices = () => invokeBridge<AudioDeviceList>('list_audio_devices');
export const cmdSelectAudioDevice = (inputId: string, outputId: string) =>
  invokeBridge<AudioDeviceList>('select_audio_device', { inputId, outputId });
export const cmdRestartAudioDriver = () => invokeBridge<void>('restart_audio_driver');
/** The backend works the spectrum out only while a window says about once a second that it shows it. */
export const cmdWatchSpectrum = () => invokeBridge<void>('watch_spectrum');
export const cmdSetMeterBallistics = (decayDbPerSec: number, peakHoldSecs: number) =>
  invokeBridge<void>('set_meter_ballistics', { decayDbPerSec, peakHoldSecs });

export interface ExportTranscriptResultDto {
  srtPath: string;
  txtPath: string;
}

export const cmdImportSidesDocument = (
  title: string,
  content: string,
  format?: 'text' | 'fdx' | 'fountain',
) => invokeBridge<RustSidesDocDto>('import_sides_document', { title, content, format });

export const cmdImportCallSheetCsv = (csvText: string, firstLavChannel = 5) =>
  invokeBridge<RustCallSheetResultDto>('import_callsheet_csv', { csvText, firstLavChannel });

export const cmdExportTakeTranscriptSrt = (req: {
  takeId: string;
  roll: string;
  scene: string;
  take: number;
  outputDir?: string;
  segments: Array<{
    start_sec: number;
    end_sec: number;
    timecode: string;
    text: string;
    confidence: number;
  }>;
}) => invokeBridge<ExportTranscriptResultDto>('export_take_transcript_srt', { req });


export const cmdGetStoragePaths = () => invokeBridge<StoragePaths>('get_storage_paths');
export const cmdSetStoragePaths = (primaryDir: string, backupDir: string | null) =>
  invokeBridge<StoragePaths>('set_storage_paths', { primaryDir, backupDir });
export const cmdPlayTake = (
  filePath: string,
  offsetSecs = 0,
  soloTrack: number | null = null,
) => invokeBridge<PlaybackStatus>('play_take', { filePath, offsetSecs, soloTrack });
export const cmdStopPlayback = () => invokeBridge<void>('stop_playback');
export const cmdImportSidesPdfBytes = (title: string, pdfBytes: number[]) =>
  invokeBridge<RustSidesDocDto>('import_sides_pdf_bytes', { title, pdfBytes });
export const cmdSetTrackName = (index: number, name: string) =>
  invokeBridge<void>('set_track_name', { index, name });
/** The track that records SLATE, -1 = none. */
export const cmdSetSlateTrack = (index: number) => invokeBridge<null>('set_slate_track', { index });
export const cmdSetTrackInputSource = (index: number, inputSource: number) =>
  invokeBridge<void>('set_track_input_source', { index, inputSource });
export const cmdRetagTakeMetadata = (req: {
  takeId: string;
  scene?: string;
  take?: number;
  circled?: boolean;
  wildTrack?: boolean;
  falseTake?: boolean;
  notes?: string;
}) => invokeBridge<string>('retag_take_metadata', { req });
export const cmdTrashTake = (takeId: string) =>
  invokeBridge<string>('trash_take', { takeId });
export const cmdPickFolder = (title?: string) =>
  invokeBridge<string | null>('pick_folder', { title });
export interface WaveformBinDto {
  amp: number;
  clipped: boolean;
}
export const cmdReadTakeWaveform = (filePath: string, bins = 48) =>
  invokeBridge<WaveformBinDto[]>('read_take_waveform', { filePath, bins });
export const cmdOpenPopoutWindow = (label: string, title: string, view: string) =>
  invokeBridge<boolean>('open_popout_window', { label, title, view });
export const cmdSetWindowZoom = (percent: number) => invokeBridge<void>('set_window_zoom', { percent });

export interface CompanionServerInfo {
  url: string;
  pin: string;
  qrUri: string;
  running: boolean;
  /** LAN devices may view sides / status and pin cues without the PIN. */
  viewWithoutPin: boolean;
  /** Last start error (port busy …), if any. */
  error?: string | null;
}
export const cmdGetCompanionInfo = () =>
  invokeBridge<CompanionServerInfo>('get_companion_info');
/** Start/stop the LAN Companion (off by default; the choice is remembered). */
export const cmdSetCompanionEnabled = (enabled: boolean) =>
  invokeBridge<CompanionServerInfo>('set_companion_enabled', { enabled });
/** Let the LAN view sides / status without the PIN (REC / STOP still need it). */
export const cmdSetCompanionViewWithoutPin = (enabled: boolean) =>
  invokeBridge<CompanionServerInfo>('set_companion_view_without_pin', { enabled });
export const cmdDetectWavBpm = (filePath: string) =>
  invokeBridge<number>('detect_wav_bpm', { filePath });
export const cmdSaveLiveTimeMachine = (durationSecs = 30) =>
  invokeBridge<{ wavPath: string; framesWritten: number; durationSecs: number; usedLiveBuffer: boolean }>(
    'save_live_time_machine',
    { durationSecs },
  );
export type AlwaysRecordTrackMode = 'mix_only' | 'armed_tracks' | 'custom';
export interface AlwaysRecordConfig {
  enabled: boolean;
  targetDir: string;
  maxGb: number;
  trackMode: AlwaysRecordTrackMode;
  customTrackIndices: number[];
}
export interface AlwaysRecordStatus {
  active: boolean;
  targetDir: string;
  usedGb: number;
  maxGb: number;
  segmentCount: number;
  pausedLowSpace: boolean;
  statusMessage: string;
}
export const cmdSetPreRollSecs = (secs: number) =>
  invokeBridge<number>('set_pre_roll_secs', { secs });
export const cmdGetAlwaysRecordConfig = () =>
  invokeBridge<AlwaysRecordConfig>('get_always_record_config');
export const cmdSetAlwaysRecordConfig = (config: AlwaysRecordConfig) =>
  invokeBridge<AlwaysRecordStatus>('set_always_record_config', { config });
export const cmdGetAlwaysRecordStatus = () =>
  invokeBridge<AlwaysRecordStatus>('get_always_record_status');
export const cmdRescueMissedTake = (durationSecs = 180) =>
  invokeBridge<import('./types').TakeEntry>('rescue_missed_take', { durationSecs });
export const cmdRescueMissedTakeByTc = (tcIn: string, tcOut: string) =>
  invokeBridge<import('./types').TakeEntry>('rescue_missed_take_by_tc', { tcIn, tcOut });
export const cmdSetTrackDsp = (patch: {
  index: number;
  gainDb?: number;
  hpfHz?: number;
  phaseInvert?: boolean;
  duganMode?: 'AUTO' | 'MANUAL' | 'OFF';
  duganWeightDb?: number;
  stereoLinkedNext?: boolean;
}) => invokeBridge<void>('set_track_dsp', { patch });
export const cmdSetMonitorState = (patch: {
  source?: string;
  dim?: boolean;
  levelPct?: number;
  mixLimiterEnabled?: boolean;
  meterTap?: string;
  holdToneOnRec?: boolean;
}) => invokeBridge<void>('set_monitor_state', { patch });

/** Rejects (with the backend's reason) if refused, e.g. while recording. */
export const cmdSetAudioFormat = (sampleRate: number, bitDepth: number, fps: string) =>
  invokeBridge<FullStateSnapshot>('set_audio_format', { sampleRate, bitDepth, fps });

/** 16, 32, 48 or 64. Rejects while recording. */
export const cmdSetTrackCount = (count: number) => invokeBridge<FullStateSnapshot>('set_track_count', { count });
/** `false`: track 16 records like the others and nothing listens to LTC. */
export const cmdSetTimecodeTrack = (on: boolean) => invokeBridge<FullStateSnapshot>('set_timecode_track', { on });

export const cmdSetTcConfig = (mode: TcMode, ubits: UbitsConfig) =>
  invokeBridge<FullStateSnapshot>('set_tc_config', { mode, ubits });
export const cmdSetAutoRoll = (enabled: boolean) =>
  invokeBridge<FullStateSnapshot>('set_auto_roll', { enabled });

export const cmdTcAction = (action: TcAction) => invokeBridge<FullStateSnapshot>('tc_action', { action });
