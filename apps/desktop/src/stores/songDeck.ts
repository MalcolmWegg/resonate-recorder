import type { ShowCueItem } from '../ipc/types';
import { useDiagnosticsStore } from './diagnosticsStore';
import { onBeat } from '../components/playback/songGrid';
import { useSongTools } from './songTools';
import { songKey, useSongCuesStore } from './takeCuesStore';

/** What the keys 1-9 and the cue bar of SHOW CUES do, also while recording. */
const song = (): ShowCueItem | undefined => {
  const { showCues, activeCueId } = useDiagnosticsStore.getState();
  return showCues.find((c) => c.id === activeCueId);
};

/** An empty number is set where the song is now; one that is set plays from there. */
export function songCue(n: number): void {
  const cue = song();
  if (!cue) return;
  const { showPositionSec, playShowFrom } = useDiagnosticsStore.getState();
  const now = Math.max(0, showPositionSec);
  const here = useSongTools.getState().snap ? onBeat(cue, now) : now;
  const at = useSongCuesStore.getState().points[songKey(cue)]?.[n];
  if (at !== undefined) playShowFrom(at);
  else useSongCuesStore.getState().setPoint(songKey(cue), n, Number(here.toFixed(2)));
}

export function clearSongCue(n: number): void {
  const cue = song();
  if (cue) useSongCuesStore.getState().setPoint(songKey(cue), n, null);
}
