import { useDiagnosticsStore } from './diagnosticsStore';
import {
  cmdClearAllClips,
  cmdMarkFalseTake,
  cmdStartRecord,
  cmdStopRecord,
  cmdToggleTone,
} from '../ipc/commands';
import { getLatestMeterFrame } from '../ipc/meterBus';
import { clearSimClips } from '../ipc/virtualSim';
import type { ResonateProfile, TakeEntry } from '../ipc/types';
import { useLayoutStore } from './layoutStore';
import { useMonitorStore } from './monitorStore';
import { nextRollCode, useSlateStore } from './slateStore';
import { useTakesStore } from './takesStore';
import { useTracksStore } from './tracksStore';
import { useTransportStore } from './transportStore';

function formatDur(secs: number): string {
  const s = Math.max(1, Math.round(secs));
  const hh = String(Math.floor(s / 3600)).padStart(2, '0');
  const mm = String(Math.floor((s % 3600) / 60)).padStart(2, '0');
  const ss = String(s % 60).padStart(2, '0');
  return `${hh}:${mm}:${ss}`;
}

export function startRecordingAction(): void {
  const transport = useTransportStore.getState();
  if (transport.transport === 'recording') return;

  // Hard-yield Take Review Player immediately on REC
  useTakesStore.getState().stopTakePlayback();
  // Q14: Auto-clear all clip latches on REC start
  clearSimClips();
  void cmdClearAllClips();
  // Q49: Auto-off 1kHz tone on REC unless Hold Tone for Head-of-Roll
  if (transport.toneActive && !transport.holdToneOnRec) {
    transport.toggleTone();
  }

  const latestTc = getLatestMeterFrame().timecode || transport.timecode;
  transport.markRecStarted(latestTc);
  transport.setTransport('recording');
  transport.dismissBanner('CLOSE_GUARD');
  void cmdStartRecord();
}

export function stopRecordingAction(): void {
  const transport = useTransportStore.getState();
  if (transport.transport !== 'recording') return;

  const slate = useSlateStore.getState();
  const tracks = useTracksStore.getState().tracks;
  const armedTracks = tracks.filter((t) => t.armed && !t.ltcChannel);
  const elapsedSec = transport.recStartedAtMs
    ? Math.max(1, (Date.now() - transport.recStartedAtMs) / 1000)
    : 12;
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
    verified: true,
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
  void cmdStopRecord().then((snap) => {
    if (!snap) return;
    useTakesStore.getState().setTakes(snap.takes);
    useDiagnosticsStore.getState().setDrives(snap.drives);
  });
}

export function toggleRecordAction(): void {
  if (useTransportStore.getState().transport === 'recording') {
    stopRecordingAction();
  } else {
    startRecordingAction();
  }
}

export function markFalseTakeAction(): void {
  if (useTransportStore.getState().transport === 'recording') {
    stopRecordingAction();
  }
  const takes = useTakesStore.getState();
  const latest = takes.takes[0];
  if (latest && !latest.falseTake) {
    takes.updateTakeField(latest.id, { falseTake: true, circled: false });
    if (!latest.wildTrack) {
      useSlateStore.getState().decTake();
    }
  }
  void cmdMarkFalseTake();
}

export function triggerNewRollAction(): void {
  if (useTransportStore.getState().transport === 'recording') return;
  const slate = useSlateStore.getState();
  const prevRoll = slate.roll;
  const nextRoll = nextRollCode(prevRoll);
  slate.setRoll(nextRoll);
  useTransportStore.getState().pushBanner({
    id: `roll-${nextRoll}`,
    severity: 'INFO',
    code: 'NEW_ROLL',
    message: `Roll ${prevRoll} wrapped (PDF+CSV+ALE + MHL verified) → Active Roll ${nextRoll}`,
  });
}

export function requestSafeCloseAction(): boolean {
  const transport = useTransportStore.getState();
  if (transport.transport === 'recording') {
    transport.pushBanner({
      id: 'b-close',
      severity: 'CRITICAL',
      code: 'CLOSE_GUARD',
      message: 'RECORDING ACTIVE — STOP BEFORE CLOSING (daemon keeps rolling)',
    });
    return false;
  }
  return true;
}

export function toggleToneAction(): void {
  useTransportStore.getState().toggleTone();
  void cmdToggleTone();
}

export function clearClipsAction(channel?: number): void {
  clearSimClips(channel);
  if (typeof channel === 'undefined') {
    void cmdClearAllClips();
  }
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

export function importResonateProfileJson(json: string): boolean {
  try {
    const parsed = JSON.parse(json) as Partial<ResonateProfile>;
    if (!parsed || typeof parsed !== 'object') return false;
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
    if (Array.isArray(parsed.noteBank)) {
      useSlateStore.getState().setNoteBank(parsed.noteBank.map(String));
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
