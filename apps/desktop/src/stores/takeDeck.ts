import type { TakeEntry } from '../ipc/types';
import { cueKey, useTakeCuesStore } from './takeCuesStore';
import { useTakesStore } from './takesStore';
import { useTransportStore } from './transportStore';

/** What the keys and the buttons of RECORDED TAKES do. Nothing here plays while recording. */
const isRecording = () => useTransportStore.getState().transport === 'recording';

/** The take on the screen: the one playing, else the chosen one, else the newest. */
export function deckTake(): TakeEntry | null {
  const { takes, playingTakeId, selectedTakeId } = useTakesStore.getState();
  return takes.find((t) => t.id === (playingTakeId ?? selectedTakeId)) ?? takes[0] ?? null;
}

export function playFrom(sec: number): void {
  const take = deckTake();
  if (take) useTakesStore.getState().jumpToTakeAtOffset(take.id, sec, isRecording());
}

/** Stays where it was, so PLAY goes on from there. */
export function stopTake(): void {
  const { playingTakeId, playheadSec, stopTakePlayback, setPlayheadSec } = useTakesStore.getState();
  if (!playingTakeId) return;
  stopTakePlayback();
  setPlayheadSec(playheadSec);
}

export function playOrStop(): void {
  const take = deckTake();
  const { playingTakeId, playheadSec } = useTakesStore.getState();
  if (!take) return;
  if (playingTakeId === take.id) stopTake();
  else playFrom(playheadSec >= take.durationSecs - 0.2 ? 0 : playheadSec);
}

/** Move by `delta` seconds, playing or not. */
export function moveBy(delta: number): void {
  const take = deckTake();
  if (!take || isRecording()) return;
  const { playheadSec, seekTakePlayback } = useTakesStore.getState();
  seekTakePlayback(Math.max(0, Math.min(take.durationSecs, playheadSec + delta)));
}

export function chooseTake(id: string): void {
  const s = useTakesStore.getState();
  if (id === deckTake()?.id) return;
  if (s.playingTakeId) s.stopTakePlayback();
  s.setPlayheadSec(0);
  s.setPlaybackSoloTrack(null);
  s.selectTake(id);
}

/** The next take down (1) or up (-1) in the list. */
export function stepTake(by: 1 | -1): void {
  const { takes } = useTakesStore.getState();
  const next = takes[takes.findIndex((t) => t.id === deckTake()?.id) + by];
  if (next) chooseTake(next.id);
}

/** An empty number is set where the take is now; one that is set plays from there. */
export function takeCue(n: number): void {
  const take = deckTake();
  if (!take || isRecording()) return;
  const at = useTakeCuesStore.getState().points[cueKey(take)]?.[n];
  if (at !== undefined) playFrom(at);
  else useTakeCuesStore.getState().setPoint(cueKey(take), n, Number(useTakesStore.getState().playheadSec.toFixed(2)));
}

export function clearTakeCue(n: number): void {
  const take = deckTake();
  if (take) useTakeCuesStore.getState().setPoint(cueKey(take), n, null);
}
