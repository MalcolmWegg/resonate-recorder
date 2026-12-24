import { listen } from '@tauri-apps/api/event';
import { useEffect } from 'react';
import { handleMeterFrame, initBackendSync } from '../ipc/backendSync';
import { isTauriRuntime, subscribeTauriMeters } from '../ipc/daemonClient';
import { publishMeterFrame, subscribeMeterFrames } from '../ipc/meterBus';
import { isDemo } from '../ipc/demoMode';
import { stepVirtualMeters } from '../ipc/virtualSim';
import { cuePositionSec } from '../ipc/showPlayer';
import type { WorkerTranscriptEvent } from '../ipc/intelligenceTypes';
import { useDiagnosticsStore } from '../stores/diagnosticsStore';
import { WINDOW_ORIGIN } from '../ipc/sidesSession';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useLayoutStore } from '../stores/layoutStore';
import { useMonitorStore } from '../stores/monitorStore';
import { useOutputMatrixStore } from '../stores/outputMatrixStore';
import { useTakesStore } from '../stores/takesStore';
import { useTakeReviewStore, type TranscriptStatus } from '../stores/takeReviewStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

/** Connects to Tauri 60fps meter events or drives deterministic Virtual Test Signal frames. */
export function useMeterLoop(): void {
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;

    let unlistenTranscript: (() => void) | null = null;
    let unlistenStatus: (() => void) | null = null;
    let unlistenSync: (() => void) | null = null;
    if (isTauriRuntime()) {
      void initBackendSync();
      unlistenSync = subscribeMeterFrames(handleMeterFrame);
      void subscribeTauriMeters().then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      });
      void listen<WorkerTranscriptEvent>(
        'transcript-ready',
        (ev) => {
          useTakeReviewStore.getState().clearStatus(ev.payload.takeId);
          if (WINDOW_ORIGIN === 'main') useIntelligenceStore.getState().upsertWorkerTranscript(ev.payload);
          useLayoutStore.getState().setStatusMessage(`Transcript ready: ${ev.payload.scene}_T${String(ev.payload.take).padStart(2, '0')}`);
        },
      ).then((fn) => {
        if (cancelled) fn();
        else unlistenTranscript = fn;
      });
      void listen<TranscriptStatus>('transcript-status', (ev) =>
        useTakeReviewStore.getState().applyStatus(ev.payload),
      ).then((fn) => {
        if (cancelled) fn();
        else unlistenStatus = fn;
      });
    } else if (isDemo()) {
      const interval = window.setInterval(() => {
        const tracks = useTracksStore.getState().tracks;
        const transport = useTransportStore.getState();
        const frame = stepVirtualMeters(
          tracks,
          transport.toneActive,
          transport.transport === 'recording',
          useOutputMatrixStore.getState().matrix,
          useMonitorStore.getState().meterTap,
        );
        publishMeterFrame(frame);
      }, 16);
      unlisten = () => window.clearInterval(interval);
    }

    // By the clock: a timer that comes late must not leave the playhead behind the sound.
    let lastTick = performance.now();
    const playbackTimer = window.setInterval(() => {
      const tick = performance.now();
      const passed = (tick - lastTick) / 1000;
      lastTick = tick;
      const takes = useTakesStore.getState();
      if (takes.playingTakeId) {
        const current = takes.takes.find((t) => t.id === takes.playingTakeId);
        if (current) {
          const next = takes.playheadSec + passed;
          if (next >= current.durationSecs) takes.stopTakePlayback();
          else takes.setPlayheadSec(next);
        }
      }
      const diag = useDiagnosticsStore.getState();
      if (diag.showPlaying) {
        // Playhead comes from the real Web Audio player; null means the cue ended.
        const pos = cuePositionSec();
        if (pos === null) diag.showEnded();
        else diag.setShowPositionSec(pos);
      }
    }, 100);

    return () => {
      cancelled = true;
      unlisten?.();
      unlistenTranscript?.();
      unlistenStatus?.();
      unlistenSync?.();
      window.clearInterval(playbackTimer);
    };
  }, []);
}
