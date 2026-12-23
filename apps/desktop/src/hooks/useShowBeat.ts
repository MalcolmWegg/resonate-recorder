import { useEffect } from 'react';
import { playClickPulse, playThumperPulse } from '../ipc/playbackAudioEngine';
import { cuePositionSec } from '../ipc/showPlayer';
import { useDiagnosticsStore } from '../stores/diagnosticsStore';

const LOOK_MS = 10;
const LAMP_MS = 100;

/**
 * Thumper, click and beat lamp of the cue that plays, on every screen. They follow the cue's own
 * position, so varispeed, seek and the A-B loop never leave them behind.
 */
export function useShowBeat(): void {
  const showPlaying = useDiagnosticsStore((s) => s.showPlaying);
  useEffect(() => {
    if (!showPlaying) return;
    let last: number | null = null;
    let lampOff = 0;
    const id = window.setInterval(() => {
      const s = useDiagnosticsStore.getState();
      const bpm = s.showCues.find((c) => c.id === s.activeCueId)?.bpm ?? null;
      const pos = cuePositionSec();
      if (bpm === null || pos === null) return;
      const at = (pos * bpm) / 60;
      const beat = Math.floor(at);
      if (beat === last) return;
      // Started, or jumped to, a place between two beats: wait for the next one.
      const midBeat = (last === null || beat !== last + 1) && at - beat > 0.1;
      last = beat;
      if (midBeat) return;
      const isBeatOne = beat % 4 === 0;
      if (s.thumperEnabled) playThumperPulse(s.thumperHz, isBeatOne);
      if (s.countInEarwig || s.countInPa) playClickPulse(isBeatOne);
      useDiagnosticsStore.setState({ beatLamp: true });
      window.clearTimeout(lampOff);
      lampOff = window.setTimeout(() => useDiagnosticsStore.setState({ beatLamp: false }), LAMP_MS);
    }, LOOK_MS);
    return () => {
      window.clearInterval(id);
      window.clearTimeout(lampOff);
      useDiagnosticsStore.setState({ beatLamp: false });
    };
  }, [showPlaying]);
}
