import { useEffect } from 'react';
import { isTauriRuntime, subscribeTauriMeters } from '../ipc/daemonClient';
import { publishMeterFrame } from '../ipc/meterBus';
import { stepVirtualMeters } from '../ipc/virtualSim';
import { useDiagnosticsStore } from '../stores/diagnosticsStore';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useTakesStore } from '../stores/takesStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

/** Connects to Tauri 60fps meter events or drives deterministic Virtual Test Signal frames. */
export function useMeterLoop(): void {
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;

    if (isTauriRuntime()) {
      void subscribeTauriMeters().then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      });
    } else {
      const interval = window.setInterval(() => {
        const tracks = useTracksStore.getState().tracks;
        const transport = useTransportStore.getState();
        const frame = stepVirtualMeters(
          tracks,
          transport.toneActive,
          transport.transport === 'recording',
        );
        publishMeterFrame(frame);
      }, 16);
      unlisten = () => window.clearInterval(interval);
    }

    const playbackTimer = window.setInterval(() => {
      const takes = useTakesStore.getState();
      if (takes.playingTakeId) {
        const current = takes.takes.find((t) => t.id === takes.playingTakeId);
        if (current) {
          const next = takes.playheadSec + 0.1;
          if (next >= current.durationSecs) takes.stopTakePlayback();
          else takes.setPlayheadSec(next);
        }
      }
      const diag = useDiagnosticsStore.getState();
      useIntelligenceStore.getState().setAutoFollowDpcPaused(diag.dpcPeakUs > 1000);
      if (diag.showPlaying) {
        const cue = diag.showCues.find((c) => c.id === diag.activeCueId);
        if (cue) {
          const rate = diag.showVarispeedPct / 100;
          let next = diag.showPositionSec + 0.1 * rate;
          if (diag.abLoopEnabled && next >= diag.abLoopEndSec) {
            next = diag.abLoopStartSec;
          } else if (next >= cue.durationSec) {
            next = 0;
          }
          diag.setShowPositionSec(next);
        }
      }
    }, 100);

    return () => {
      cancelled = true;
      unlisten?.();
      window.clearInterval(playbackTimer);
    };
  }, []);
}
