import { emit, listen } from '@tauri-apps/api/event';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useLiveFollowStore } from '../stores/liveFollowStore';
import { isTauriRuntime } from './daemonClient';
import { loadPdfIntoStore, WINDOW_ORIGIN } from './sidesSession';

/** Sides state both windows share, so the pop-out shows and controls the same script. */
const INTEL_KEYS = [
  'sidesDoc', 'pinnedCues', 'activeElementId', 'activeSpeakerTracks', 'nextSpeakerTracks', 'nextSpeakerLabel',
  'autoFollowEnabled', 'autoFollowManualPaused', 'sidesManualScene', 'sidesHeardScene', 'transcripts', 'callSheetName',
] as const;
const LIVE_KEYS = ['pack', 'state', 'heard', 'message', 'installing'] as const;

type Payload = { from: string; intel?: Record<string, unknown>; live?: Record<string, unknown> };

function pick(obj: object, keys: readonly string[], prev?: object) {
  const out: Record<string, unknown> = {};
  const src = obj as Record<string, unknown>;
  const old = prev as Record<string, unknown> | undefined;
  for (const k of keys) if (!old || src[k] !== old[k]) out[k] = src[k];
  return Object.keys(out).length ? out : undefined;
}

/** Mirror the Sides state between the main window and the pop-out over app events. */
export function startSidesMirror(): () => void {
  if (!isTauriRuntime()) return () => undefined;
  let applying = false;
  const send = (p: Omit<Payload, 'from'>) => {
    if (!applying && (p.intel || p.live)) void emit('sides-mirror', { from: WINDOW_ORIGIN, ...p }).catch(() => null);
  };
  const full = () => send({ intel: pick(useIntelligenceStore.getState(), INTEL_KEYS), live: pick(useLiveFollowStore.getState(), LIVE_KEYS) });
  const offIntel = useIntelligenceStore.subscribe((s, prev) => send({ intel: pick(s, INTEL_KEYS, prev) }));
  const offLive = useLiveFollowStore.subscribe((s, prev) => send({ live: pick(s, LIVE_KEYS, prev) }));
  const unlisten: Array<() => void> = [];
  void listen<Payload>('sides-mirror', (ev) => {
    if (ev.payload.from === WINDOW_ORIGIN) return;
    applying = true;
    try {
      if (ev.payload.intel) useIntelligenceStore.setState(ev.payload.intel);
      if (ev.payload.live) useLiveFollowStore.setState(ev.payload.live);
    } finally {
      applying = false;
    }
  }).then((fn) => unlisten.push(fn));
  void listen<string>('sides-mirror-request', (ev) => {
    if (ev.payload !== WINDOW_ORIGIN) full();
  }).then((fn) => unlisten.push(fn));
  if (WINDOW_ORIGIN === 'popout') {
    void listen('sides-pdf-changed', () => void loadPdfIntoStore()).then((fn) => unlisten.push(fn));
    void loadPdfIntoStore();
    void emit('sides-mirror-request', WINDOW_ORIGIN).catch(() => null);
  }
  return () => {
    offIntel();
    offLive();
    unlisten.forEach((fn) => fn());
  };
}
