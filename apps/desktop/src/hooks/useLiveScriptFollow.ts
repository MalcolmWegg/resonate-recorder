import { listen } from '@tauri-apps/api/event';
import { useEffect, useMemo, useRef } from 'react';
import { buildFollowSteps, nextSpeakerLabel } from '../ipc/autoFollow';
import { resolveActiveScene } from '../ipc/companionSides';
import { isTauriRuntime } from '../ipc/daemonClient';
import type { SidesSceneItem } from '../ipc/intelligenceTypes';
import { WINDOW_ORIGIN } from '../ipc/sidesSession';
import { cmdLiveFollowNewTake, cmdStartLiveFollow, cmdStopLiveFollow, useLiveFollowStore, type ScriptFollowEvent } from '../stores/liveFollowStore';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useSlateStore } from '../stores/slateStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

function spokenLines(scene: SidesSceneItem) {
  const out: { scene: string; elementId: string; character: string; text: string }[] = [];
  for (const el of scene.elements) {
    const blocks = el.kind === 'action' ? [] : [el.block, el.left, el.right];
    for (const b of blocks) {
      if (b && b.lines.length > 0) out.push({ scene: scene.sceneNumber, elementId: el.id, character: b.character, text: b.lines.join(' ') });
    }
  }
  return out;
}

/**
 * Word-based live follow: while AUTO-FOLLOW is on and the recogniser pack is installed,
 * the backend listens to the program mix and reports which line is being spoken. It knows
 * the whole script and starts from the scene on screen, so a slate that names another
 * scene does not leave it in the dark. The listener restarts on scene change; at the start of a take it only forgets the position,
 * so it keeps every word spoken around the REC press.
 */
export function useLiveScriptFollow(): void {
  const enabled = useIntelligenceStore((s) => s.autoFollowEnabled);
  const sidesDoc = useIntelligenceStore((s) => s.sidesDoc);
  const slateScene = useSlateStore((s) => s.scene);
  const manualScene = useIntelligenceStore((s) => s.sidesManualScene);
  const scene = manualScene ?? slateScene;
  const recording = useTransportStore((s) => s.transport === 'recording');
  const installed = useLiveFollowStore((s) => Boolean(s.pack?.installed));

  const wasRecording = useRef(recording);
  const spoken = useMemo(() => JSON.stringify(sidesDoc.scenes.flatMap(spokenLines)), [sidesDoc]);

  useEffect(() => {
    if (isTauriRuntime()) void useLiveFollowStore.getState().refreshPack();
  }, []);

  useEffect(() => {
    if (recording && !wasRecording.current && isTauriRuntime() && enabled && installed && WINDOW_ORIGIN === 'main') void cmdLiveFollowNewTake();
    wasRecording.current = recording;
  }, [recording, enabled, installed]);

  useEffect(() => {
    if (!isTauriRuntime() || !enabled || !installed || WINDOW_ORIGIN !== 'main') return undefined;
    const script = useIntelligenceStore.getState().sidesDoc;
    const active = resolveActiveScene(script, null, scene);
    if (!active) return undefined;
    // It starts from the slate and has heard nothing yet, so what was heard before goes away.
    useIntelligenceStore.setState({ sidesHeardScene: null });
    useIntelligenceStore.getState().setActiveElement(null, [], [], null);
    const lines = script.scenes.flatMap(spokenLines);
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    void listen<ScriptFollowEvent>('script-follow', (ev) => {
      const p = ev.payload;
      useLiveFollowStore.getState().applyEvent(p);
      if (p.state !== 'following' || !p.elementId) return;
      const tracks = useTracksStore.getState().tracks;
      const heard = script.scenes.find((sc) => sc.elements.some((e) => e.id === p.elementId)) ?? active;
      const sidesHeardScene = heard === active ? null : heard.sceneNumber;
      const sides = useIntelligenceStore.getState();
      // Another scene turns the page: not while a person is reading somewhere else.
      if (!sides.autoFollowManualPaused && sides.sidesHeardScene !== sidesHeardScene) useIntelligenceStore.setState({ sidesHeardScene });
      const steps = buildFollowSteps(heard, tracks);
      const idx = steps.findIndex((s) => s.elementId === p.elementId);
      const next = nextSpeakerLabel(steps, idx, tracks);
      useIntelligenceStore.getState().setActiveElement(p.elementId, steps[idx]?.trackIndices ?? [], next.tracks, next.label);
    }).then((fn) => {
      if (cancelled) fn();
      else unlisten = fn;
    });
    void cmdStartLiveFollow(active.sceneNumber, lines).then((started) => {
      if (!started) useLiveFollowStore.getState().setOff();
    });
    return () => {
      cancelled = true;
      unlisten?.();
      void cmdStopLiveFollow();
      useLiveFollowStore.getState().setOff();
    };
  }, [enabled, installed, spoken, scene]);
}
