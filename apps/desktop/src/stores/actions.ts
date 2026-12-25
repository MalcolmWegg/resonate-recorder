import {
  cmdClearAllClips,
  cmdMarkFalseTake,
  cmdStartRecord,
  cmdStopRecord,
  cmdToggleTone,
} from '../ipc/commands';
import { applySnapshot, flushBackendSync, refreshFromBackend, reportBackendError } from '../ipc/backendSync';
import { isTauriRuntime } from '../ipc/daemonClient';
import { getLatestMeterFrame } from '../ipc/meterBus';
import { clearSimClips } from '../ipc/virtualSim';
import type { ResonateProfile, TakeEntry } from '../ipc/types';
import { useLayoutStore } from './layoutStore';
import { useMonitorStore } from './monitorStore';
import { nextRollCode, useSlateStore } from './slateStore';
import { useTakesStore } from './takesStore';
import { persistTemplates } from './trackTemplates';
import { useTracksStore } from './tracksStore';
import { useTransportStore } from './transportStore';

function formatDur(secs: number): string {
  const s = Math.max(1, Math.round(secs));
  const hh = String(Math.floor(s / 3600)).padStart(2, '0');
  const mm = String(Math.floor((s % 3600) / 60)).padStart(2, '0');
  const ss = String(s % 60).padStart(2, '0');
  return `${hh}:${mm}:${ss}`;
}

let recordBusy = false;

/** True while a start/stop request is in flight (prevents double-triggering REC). */
export function isRecordRequestPending(): boolean {
  return recordBusy;
}

function startDemoRecording(): void {
  const transport = useTransportStore.getState();
  if (transport.toneActive && !transport.holdToneOnRec) {
    transport.toggleTone();
  }
  const latestTc = getLatestMeterFrame().timecode || transport.timecode;
  transport.markRecStarted(latestTc);
  transport.setTransport('recording');
  transport.dismissBanner('CLOSE_GUARD');
}

/**
 * Start recording. In the desktop app the UI only shows RECORDING after the recorder
 * backend has confirmed that files are open and audio is flowing; any refusal (no tracks
 * armed, drive not writable, interface failed …) is shown as a CRITICAL banner.
 */
export async function startRecordingAction(): Promise<boolean> {
  const transport = useTransportStore.getState();
  if (transport.transport === 'recording' || recordBusy) return false;

  // Hard-yield Take Review Player immediately on REC
  useTakesStore.getState().stopTakePlayback();
  // Q14: Auto-clear all clip latches on REC start
  clearSimClips();

  if (!isTauriRuntime()) {
    startDemoRecording();
    return true;
  }
  recordBusy = true;
  try {
    await flushBackendSync();
    const snap = await cmdStartRecord();
    if (snap) applySnapshot(snap);
    const t = useTransportStore.getState();
    t.markRecStarted(getLatestMeterFrame().timecode || t.timecode);
    t.dismissBanner('REC_START');
    return true;
  } catch (err) {
    reportBackendError(`NOT RECORDING — ${String(err)}`, 'REC_START');
    await refreshFromBackend().catch(() => undefined);
    return false;
  } finally {
    recordBusy = false;
  }
}

function stopDemoRecording(): void {
  const transport = useTransportStore.getState();
  const slate = useSlateStore.getState();
  const tracks = useTracksStore.getState().tracks;
  const armedTracks = tracks.filter((t) => t.armed && !t.ltcChannel);
  const elapsedSec = transport.recStartedAtMs
    ? Math.max(1, (Date.now() - transport.recStartedAtMs) / 1000)
    : 1;
  const suffix = slate.wildArmed ? '_WILD' : '';
  const filename = `${slate.scene}${suffix}_T${String(slate.take).padStart(2, '0')}.WAV`;
  const entry: TakeEntry = {
    id: `tk-${Date.now()}`,
    scene: slate.scene,
    take: slate.take,
    roll: slate.roll,
    tcStart: transport.recStartTc,
    durationSecs: elapsedSec,
    durationTc: formatDur(elapsedSec),
    trackCount: armedTracks.length,
    circled: false,
    wildTrack: slate.wildArmed,
    falseTake: false,
    notes: slate.notes,
    filename,
    // Browser demo: nothing is written to disk, so the take is never "verified".
    verified: false,
    trackNames: armedTracks.map((t) => t.name),
  };
  useTakesStore.getState().prependTake(entry);
  transport.setTransport('idle');
  transport.dismissBanner('CLOSE_GUARD');
  slate.setNotes('');
  // Q3 + MIXER_JUDGMENT §3: Auto-increment on STOP unless Wild Track
  if (!slate.wildArmed) {
    slate.incTake();
  }
  slate.setWildArmed(false);
}

/**
 * Stop recording. In the desktop app the take only appears in the log once the backend
 * has finalized the file; its verified flag, duration and any write/mirror errors come
 * from the backend.
 */
export async function stopRecordingAction(): Promise<boolean> {
  const transport = useTransportStore.getState();
  if (transport.transport !== 'recording' || recordBusy) return false;
  if (!isTauriRuntime()) {
    stopDemoRecording();
    return true;
  }
  recordBusy = true;
  try {
    await flushBackendSync();
    const snap = await cmdStopRecord();
    if (snap) applySnapshot(snap);
    useTransportStore.getState().dismissBanner('REC_STOP');
    return true;
  } catch (err) {
    reportBackendError(`STOP FAILED — ${String(err)}`, 'REC_STOP');
    await refreshFromBackend().catch(() => undefined);
    return false;
  } finally {
    recordBusy = false;
  }
}

export function toggleRecordAction(): void {
  if (useTransportStore.getState().transport === 'recording') {
    void stopRecordingAction();
  } else {
    void startRecordingAction();
  }
}

export async function markFalseTakeAction(): Promise<void> {
  if (isTauriRuntime()) {
    try {
      await flushBackendSync();
      const snap = await cmdMarkFalseTake();
      if (snap) applySnapshot(snap);
    } catch (err) {
      reportBackendError(`False take failed — ${String(err)}`, 'REC_STOP');
      await refreshFromBackend().catch(() => undefined);
    }
    return;
  }
  if (useTransportStore.getState().transport === 'recording') {
    stopDemoRecording();
  }
  const takes = useTakesStore.getState();
  const latest = takes.takes[0];
  if (latest && !latest.falseTake) {
    takes.updateTakeField(latest.id, { falseTake: true, circled: false });
    if (!latest.wildTrack) {
      useSlateStore.getState().decTake();
    }
  }
}

export function triggerNewRollAction(): void {
  if (useTransportStore.getState().transport === 'recording') return;
  const slate = useSlateStore.getState();
  const prevRoll = slate.roll;
  const nextRoll = nextRollCode(prevRoll);
  // Pushed to the recorder backend by the slate sync subscriber.
  slate.setRoll(nextRoll);
  useTransportStore.getState().pushBanner({
    id: `roll-${nextRoll}`,
    severity: 'INFO',
    code: 'NEW_ROLL',
    message: `Active Roll ${nextRoll} (Roll ${prevRoll} closed: its reports and checksums are written when the drives are free)`,
  });
}

export function requestSafeCloseAction(): boolean {
  const transport = useTransportStore.getState();
  if (transport.transport === 'recording') {
    transport.pushBanner({
      id: 'b-close',
      severity: 'CRITICAL',
      code: 'CLOSE_GUARD',
      message: 'RECORDING ACTIVE — STOP BEFORE CLOSING',
    });
    return false;
  }
  return true;
}

export function toggleToneAction(): void {
  if (!isTauriRuntime()) {
    useTransportStore.getState().toggleTone();
    return;
  }
  void cmdToggleTone()
    .then((snap) => {
      if (snap) useTransportStore.setState({ toneActive: snap.toneActive });
    })
    .catch((err) => reportBackendError(`Tone failed — ${String(err)}`, 'REC_STOP'));
}

export function clearClipsAction(channel?: number): void {
  clearSimClips(channel);
  void cmdClearAllClips(channel);
}

export function exportResonateProfileJson(): string {
  const layout = useLayoutStore.getState();
  const slate = useSlateStore.getState();
  const tracks = useTracksStore.getState();
  const monitor = useMonitorStore.getState();
  const profile: ResonateProfile = {
    version: '1.0.0',
    theme: layout.theme,
    uiScale: layout.uiScale,
    tcFontSize: layout.tcFontSize,
    meterOrientation: layout.meterOrientation,
    noteBank: slate.noteBank,
    trackTemplates: tracks.templates,
    soloMode: monitor.soloMode,
    meterTap: monitor.meterTap,
  };
  return JSON.stringify(profile, null, 2);
}

const PROFILE_FIELDS: Array<keyof ResonateProfile> = [
  'theme', 'uiScale', 'tcFontSize', 'meterOrientation', 'noteBank', 'trackTemplates', 'soloMode', 'meterTap',
];

export function importResonateProfileJson(json: string): boolean {
  try {
    const parsed = JSON.parse(json) as Partial<ResonateProfile>;
    if (!parsed || typeof parsed !== 'object') return false;
    // Some other JSON, or a profile that was cut short: say so, instead of "applied".
    if (!PROFILE_FIELDS.some((field) => field in parsed)) return false;
    const layout = useLayoutStore.getState();
    if (parsed.theme === 'dark' || parsed.theme === 'sun') layout.setTheme(parsed.theme);
    if (
      parsed.uiScale === 85 ||
      parsed.uiScale === 100 ||
      parsed.uiScale === 115 ||
      parsed.uiScale === 130
    ) {
      layout.setUiScale(parsed.uiScale);
    }
    if (parsed.tcFontSize === 48 || parsed.tcFontSize === 64) {
      layout.setTcFontSize(parsed.tcFontSize);
    }
    if (
      (parsed.meterOrientation === 'horizontal' || parsed.meterOrientation === 'vertical') &&
      parsed.meterOrientation !== layout.meterOrientation
    ) {
      layout.toggleMeterOrientation();
    }
    if (Array.isArray(parsed.noteBank)) {
      useSlateStore.getState().setNoteBank(parsed.noteBank.map(String));
    }
    if (Array.isArray(parsed.trackTemplates)) {
      const templates = parsed.trackTemplates.filter((t) => t?.name && Array.isArray(t.trackNames));
      useTracksStore.setState({ templates });
      persistTemplates(templates);
    }
    if (parsed.soloMode === 'EXCLUSIVE' || parsed.soloMode === 'ADDITIVE') {
      useMonitorStore.getState().setSoloMode(parsed.soloMode);
    }
    if (parsed.meterTap === 'PRE_FADER' || parsed.meterTap === 'POST_FADER') {
      useMonitorStore.getState().setMeterTap(parsed.meterTap);
    }
    return true;
  } catch {
    return false;
  }
}
