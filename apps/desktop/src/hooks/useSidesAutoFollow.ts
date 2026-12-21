import { useEffect } from 'react';
import { buildFollowSteps, initialFollowState, nextSpeakerLabel, stepFollow, type FollowState } from '../ipc/autoFollow';
import { subscribeMeterFrames } from '../ipc/meterBus';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useSlateStore } from '../stores/slateStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

const SAMPLE_MS = 50;

/**
 * Drive the Sides highlight from the lav meters while AUTO-FOLLOW is on (see `autoFollow.ts`).
 * Restarts at the scene's first speech when the slate scene changes or a take starts.
 */
export function useSidesAutoFollow(): void {
  const enabled = useIntelligenceStore((s) => s.autoFollowEnabled && !s.autoFollowManualPaused);
  const sidesDoc = useIntelligenceStore((s) => s.sidesDoc);
  const scene = useSlateStore((s) => s.scene);
  const tracks = useTracksStore((s) => s.tracks);
  const recording = useTransportStore((s) => s.transport === 'recording');

  useEffect(() => {
    if (!enabled) return undefined;
    const active =
      sidesDoc.scenes.find((sc) => sc.sceneNumber.toUpperCase() === scene.toUpperCase()) ?? sidesDoc.scenes[0] ?? null;
    const steps = buildFollowSteps(active, tracks);
    if (steps.length === 0) return undefined;
    let state: FollowState = initialFollowState();
    let lastIdx = -1;
    let lastSample = 0;
    const publish = () => {
      if (state.stepIdx === lastIdx) return;
      lastIdx = state.stepIdx;
      const step = steps[state.stepIdx];
      const next = nextSpeakerLabel(steps, state.stepIdx, tracks);
      useIntelligenceStore.getState().setActiveElement(step.elementId, step.trackIndices, next.tracks, next.label);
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
  }, [enabled, sidesDoc, scene, tracks, recording]);
}
