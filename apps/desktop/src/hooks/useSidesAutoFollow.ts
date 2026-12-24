import { useEffect } from 'react';
import { buildFollowSteps, initialFollowState, nextSpeakerLabel, stepFollow, type FollowState } from '../ipc/autoFollow';
import { subscribeMeterFrames } from '../ipc/meterBus';
import { WINDOW_ORIGIN } from '../ipc/sidesSession';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useLiveFollowStore } from '../stores/liveFollowStore';
import { useSlateStore } from '../stores/slateStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

const SAMPLE_MS = 50;

/**
 * Fallback follow from the lav meters while AUTO-FOLLOW is on and the word-based live
 * follow pack is not installed (see `autoFollow.ts`).
 * Restarts at the scene's first speech when the slate scene changes or a take starts.
 */
export function useSidesAutoFollow(): void {
  const enabled = useIntelligenceStore((s) => s.autoFollowEnabled && !s.autoFollowManualPaused);
  const sidesDoc = useIntelligenceStore((s) => s.sidesDoc);
  const slateScene = useSlateStore((s) => s.scene);
  const manualScene = useIntelligenceStore((s) => s.sidesManualScene);
  const scene = manualScene ?? slateScene;
  const tracks = useTracksStore((s) => s.tracks);
  const recording = useTransportStore((s) => s.transport === 'recording');
  // Word-based live follow takes over when its pack is installed and working.
  const liveActive = useLiveFollowStore((s) => Boolean(s.pack?.installed) && s.state !== 'error');

  useEffect(() => {
    if (!enabled || liveActive || WINDOW_ORIGIN !== 'main') return undefined;
    const active =
      sidesDoc.scenes.find((sc) => sc.sceneNumber.toUpperCase() === scene.toUpperCase()) ?? sidesDoc.scenes[0] ?? null;
    const steps = buildFollowSteps(active, tracks);
    if (steps.length === 0) return undefined;
    let state: FollowState = initialFollowState();
    let lastIdx: number | null = null;
    let lastSample = 0;
    const publish = () => {
      // Until the first speaker is heard no line is lit, only who comes next.
      const idx = state.heard ? state.stepIdx : -1;
      if (idx === lastIdx) return;
      lastIdx = idx;
      const step = steps[idx];
      const next = nextSpeakerLabel(steps, idx, tracks);
      useIntelligenceStore.getState().setActiveElement(step?.elementId ?? null, step?.trackIndices ?? [], next.tracks, next.label);
    };
    publish();
    return subscribeMeterFrames((frame) => {
      const now = performance.now();
      if (lastSample === 0) lastSample = now;
      const dt = now - lastSample;
      if (dt < SAMPLE_MS) return;
      lastSample = now;
      state = stepFollow(state, steps, frame.rmsDbfs, Math.min(dt, 250));
      publish();
    });
  }, [enabled, liveActive, sidesDoc, scene, tracks, recording]);
}
