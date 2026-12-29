import { useEffect } from 'react';
import { playClickPulse, playThumperPulse } from '../ipc/playbackAudioEngine';
import { cuePositionSec } from '../ipc/showPlayer';
import { beatAt, isBeatOne } from '../components/playback/songGrid';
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
      const cue = s.showCues.find((c) => c.id === s.activeCueId);
      const pos = cuePositionSec();
      const at = cue && pos !== null ? beatAt(cue, pos) : null;
      if (at === null) return;
      const beat = Math.floor(at);
      if (beat === last) return;
      // Started, or jumped to, a place between two beats: wait for the next one.
      const midBeat = (last === null || beat !== last + 1) && at - beat > 0.1;
      last = beat;
      if (midBeat) return;
      const one = isBeatOne(beat);
      if (s.thumperEnabled) playThumperPulse(s.thumperHz, one);
      if (s.countInEarwig || s.countInPa) playClickPulse(one);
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
