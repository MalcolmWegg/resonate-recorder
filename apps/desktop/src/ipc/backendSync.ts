/**
 * Keeps the React stores and the Rust `DesktopEngine` in lock-step in the desktop app.
 *
 * The backend is the single source of truth for transport, slate, track arm and the take
 * log: the UI hydrates from `get_full_state`, pushes every slate / arm / solo edit to the
 * backend, and re-reads backend state whenever the meter stream reports that it changed
 * outside a UI command (remote control). In the browser demo (no Tauri) this is a no-op.
 */
import { cmdGetFullState, cmdSetSlate, cmdSyncTracks } from './commands';
import { applyMonitorSnapshot, pushMonitor, sendMeterBallistics } from './monitorSync';
import { useStartupStore } from '../stores/startupStore';
import { isTauriRuntime } from './daemonClient';
import type { FullStateSnapshot, MeterFrame, StatusBanner } from './types';
import { useDiagnosticsStore } from '../stores/diagnosticsStore';
import { useMonitorStore } from '../stores/monitorStore';
import { useOutputMatrixStore } from '../stores/outputMatrixStore';
import { useSlateStore } from '../stores/slateStore';
import { useTakesStore } from '../stores/takesStore';
import { tcFields, useTcStore } from '../stores/tcStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

/** Banner codes raised/cleared by the backend health monitor. */
export const BACKEND_BANNER_CODES = [
  'AUDIO_DEVICE',
  'DROPOUT',
  'REC_FAIL',
  'BACKUP_FAIL',
  'UNPATCHED',
  'REMOTE',
  'ALWAYS_RECORD',
  'COMPANION',
  'NO_INPUT',
  'PREROLL_SHORT',
  'MIRROR_VERIFY',
  'LTC_LOST',
  'AUDIO_OPEN',
  'TAKE_RECOVERED',
  'REC_FOLDER',
  'DRIVE_GONE',
  'DRIVE_SPACE',
  'DRIVE_SLOW',
  'TAKE_LOG',
  'LTC_OUT',
] as const;

const SYNC_ERROR_CODE = 'BACKEND_SYNC';
const RETRY_MS = 1000;

let applying = false;
let started = false;
let lastStateRev = 0;
let pending: Promise<unknown> = Promise.resolve();
let unsubscribers: Array<() => void> = [];

interface SlateFields {
  scene: string;
  take: number;
  roll: string;
  notes: string;
  wildArmed: boolean;
}
let lastSlate: SlateFields | null = null;
type TrackFlags = Record<'armed' | 'solo' | 'pfl', boolean[]>;
let lastFlags: TrackFlags = { armed: [], solo: [], pfl: [] };

function pickSlate(): SlateFields {
  const s = useSlateStore.getState();
  return { scene: s.scene, take: s.take, roll: s.roll, notes: s.notes, wildArmed: s.wildArmed };
}

function trackFlags(): TrackFlags {
  const tracks = [...useTracksStore.getState().tracks].sort((a, b) => a.index - b.index);
  return { armed: tracks.map((t) => t.armed), solo: tracks.map((t) => t.solo), pfl: tracks.map((t) => t.pfl) };
}

/** Report a backend refusal/failure as a visible banner. */
export function reportBackendError(message: string, code = SYNC_ERROR_CODE): void {
  useTransportStore.getState().pushBanner({
    id: `b-${code}`,
    severity: 'CRITICAL',
    code,
    message,
  });
}

/** Apply a backend snapshot to every store (without echoing changes back). */
export function applySnapshot(snap: FullStateSnapshot): void {
  applying = true;
  try {
    useSlateStore.setState({
      project: snap.project,
      roll: snap.roll,
      scene: snap.scene,
      take: snap.take,
      notes: snap.notes,
      wildArmed: snap.wildArmed,
    });
    useTransportStore.setState({
      transport: snap.transport,
      fps: snap.fps,
      sampleRate: snap.sampleRate,
      bitDepth: snap.bitDepth,
      preRollSecs: snap.preRollSecs > 0 ? snap.preRollSecs : useTransportStore.getState().preRollSecs,
      preRollEnabled: snap.preRollSecs > 0,
      timecode: snap.timecode,
      tcSource: snap.tcSource,
      tcLocked: snap.tcLocked,
      toneActive: snap.toneActive,
    });
    useTcStore.setState(tcFields(snap));
    useTracksStore.setState((s) => ({
      tracks: s.tracks.map((t) => {
        const b = snap.tracks.find((bt) => bt.index === t.index);
        return b
          ? {
              ...t,
              armed: b.armed,
              solo: b.solo,
              pfl: b.pfl,
              mute: b.mute,
              gainDb: b.gainDb,
              hpfHz: b.hpfHz,
              phaseInvert: b.phaseInvert,
              duganMode: b.duganMode,
              name: b.name,
              inputSource: b.inputSource,
              ltcChannel: b.ltcChannel,
            }
          : t;
      }),
    }));
    applyMonitorSnapshot(snap.monitor);
    useTakesStore.getState().setTakes(snap.takes);
    useDiagnosticsStore.getState().setDrives(snap.drives);
    applyBackendBanners(snap.banners);
    // Recording may have been stopped elsewhere (hotkey, companion, pedal): drop the close guard.
    if (snap.transport !== 'recording') useTransportStore.getState().dismissBanner('CLOSE_GUARD');
    lastSlate = pickSlate();
    lastFlags = trackFlags();
  } finally {
    applying = false;
  }
}

/** Replace backend-owned banners with the backend's current set. */
export function applyBackendBanners(banners: StatusBanner[]): void {
  const transport = useTransportStore.getState();
  const owned = new Set<string>(BACKEND_BANNER_CODES);
  const incoming = new Set(banners.map((b) => b.code));
  for (const b of transport.banners) {
    if (owned.has(b.code) && !incoming.has(b.code)) transport.dismissBanner(b.code);
  }
  for (const b of banners) {
    const cur = useTransportStore.getState().banners.find((x) => x.code === b.code);
    if (!cur || cur.message !== b.message || cur.severity !== b.severity) transport.pushBanner(b);
  }
}

/** Re-read the full backend state and apply it. */
export async function refreshFromBackend(): Promise<void> {
  const edited = () => [useTracksStore, useSlateStore, useMonitorStore].map((s) => s.getState());
  const before = edited();
  const snap = await cmdGetFullState();
  if (!snap) return;
  if (started && edited().some((s, i) => s !== before[i])) {
    // The operator changed something meanwhile: never show the older answer over it.
    void enqueue(refreshFromBackend);
    return;
  }
  applySnapshot(snap);
  await useOutputMatrixStore.getState().sync().catch(() => undefined);
}

function enqueue<T>(job: () => Promise<T>): Promise<T> {
  const next = pending.then(job, job);
  pending = next.catch(() => undefined);
  return next;
}

async function pushSlate(): Promise<void> {
  const cur = pickSlate();
  const prev = lastSlate;
  if (!prev) return;
  const diff: Partial<SlateFields> = {};
  (Object.keys(cur) as Array<keyof SlateFields>).forEach((k) => {
    if (cur[k] !== prev[k]) (diff as Record<string, unknown>)[k] = cur[k];
  });
  if (Object.keys(diff).length === 0) return;
  lastSlate = cur;
  try {
    await cmdSetSlate(diff);
    useTransportStore.getState().dismissBanner(SYNC_ERROR_CODE);
  } catch (err) {
    reportBackendError(String(err));
    await refreshFromBackend().catch(() => undefined);
  }
}

async function pushTracks(): Promise<void> {
  const flags = trackFlags();
  if (JSON.stringify(flags) === JSON.stringify(lastFlags)) return;
  lastFlags = flags;
  try {
    await cmdSyncTracks(flags.armed, flags.solo, flags.pfl);
    useTransportStore.getState().dismissBanner(SYNC_ERROR_CODE);
  } catch (err) {
    reportBackendError(String(err));
    await refreshFromBackend().catch(() => undefined);
  }
}

async function pushPhones(): Promise<void> {
  try {
    await pushMonitor();
  } catch (err) {
    reportBackendError(String(err));
    await refreshFromBackend().catch(() => undefined);
  }
}

/** Resolve once every queued slate/track push has reached the backend. */
export async function flushBackendSync(): Promise<void> {
  if (!started) return;
  await enqueue(async () => {
    await pushSlate();
    await pushTracks();
    await pushPhones();
  });
}

/** Apply backend-only fields carried on every meter frame. */
export function handleMeterFrame(frame: MeterFrame): void {
  if (!started) return;
  const t = useTransportStore.getState();
  if (frame.tcSource !== undefined && (t.tcSource !== frame.tcSource || t.tcLocked !== frame.tcLocked)) {
    useTransportStore.setState({ tcSource: frame.tcSource, tcLocked: !!frame.tcLocked });
  }
  const tc = useTcStore.getState();
  if (frame.tcStatus !== undefined && (tc.status !== frame.tcStatus || tc.userBits !== frame.userBits)) {
    useTcStore.setState({ status: frame.tcStatus, userBits: frame.userBits ?? '' });
  }
  if (frame.banners) applyBackendBanners(frame.banners);
  const d = useDiagnosticsStore.getState();
  if (d.dpcPeakUs !== frame.dpcPeakUs || d.dpcSeverity !== frame.dpcSeverity) {
    useDiagnosticsStore.setState({
      dpcPeakUs: frame.dpcPeakUs,
      dpcP99Us: frame.dpcP99Us,
      dpcSeverity: frame.dpcSeverity,
    });
  }
  if (frame.stateRev !== undefined && frame.stateRev !== lastStateRev) {
    lastStateRev = frame.stateRev;
    void enqueue(refreshFromBackend);
  }
}

/** Hydrate from the backend and start pushing UI edits to it (desktop app only). */
export async function initBackendSync(): Promise<void> {
  if (started || !isTauriRuntime()) return;
  started = true;
  while (started) {
    try {
      await refreshFromBackend();
      useTransportStore.getState().dismissBanner(SYNC_ERROR_CODE);
      sendMeterBallistics();
      useStartupStore.setState({ ready: true });
      break;
    } catch (err) {
      reportBackendError(`Could not load recorder state: ${String(err)}`);
      await new Promise((r) => setTimeout(r, RETRY_MS));
    }
  }
  unsubscribers.push(
    useSlateStore.subscribe(() => {
      if (!applying) void enqueue(pushSlate);
    }),
    useTracksStore.subscribe(() => {
      if (!applying) void enqueue(pushTracks);
    }),
    useMonitorStore.subscribe(() => {
      if (!applying) void enqueue(pushPhones);
    }),
  );
}

/** Test helper: reset module state. */
export function resetBackendSyncForTests(): void {
  unsubscribers.forEach((u) => u());
  unsubscribers = [];
  started = false;
  applying = false;
  lastStateRev = 0;
  lastSlate = null;
  lastFlags = { armed: [], solo: [], pfl: [] };
  pending = Promise.resolve();
}
