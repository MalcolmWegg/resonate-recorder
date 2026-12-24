import { useEffect } from 'react';
import { useDiagnosticsStore } from '../stores/diagnosticsStore';
import { clearTakeCue, moveBy, playOrStop, stepTake, stopTake, takeCue } from '../stores/takeDeck';
import { clearSongCue, songCue } from '../stores/songDeck';
import { useTakeReviewStore } from '../stores/takeReviewStore';
import { isTypingElement } from './useHotkeys';

/** The number on the key itself, whatever Shift or a French keyboard makes of it. */
function digitOf(e: KeyboardEvent): number | null {
  const row = /^Digit(\d)$/.exec(e.code);
  if (row) return Number(row[1]);
  return /^Numpad\d$/.test(e.code) && /^\d$/.test(e.key) ? Number(e.key) : null;
}

const TAKE_KEYS: Record<string, (() => void) | undefined> = {
  k: playOrStop,
  j: () => moveBy(-5),
  l: () => moveBy(5),
  arrowleft: () => moveBy(-1),
  arrowright: () => moveBy(1),
  arrowup: () => stepTake(-1),
  arrowdown: () => stepTake(1),
  home: () => moveBy(-Infinity),
};

const show = () => useDiagnosticsStore.getState();
const showMove = (delta: number) => show().seekShow(show().showPositionSec + delta);
const showStep = (by: number) => {
  const { showCues, activeCueId, selectCue } = show();
  const next = showCues[showCues.findIndex((c) => c.id === activeCueId) + by];
  if (next) selectCue(next.id);
};
const SHOW_KEYS: Record<string, (() => void) | undefined> = {
  k: () => show().toggleShowPlaying(),
  j: () => showMove(-5),
  l: () => showMove(5),
  arrowleft: () => showMove(-1),
  arrowright: () => showMove(1),
  arrowup: () => showStep(-1),
  arrowdown: () => showStep(1),
  home: () => showMove(-Infinity),
  a: () => show().stepAbLoop(),
  b: () => show().tapTempo(),
};
/** Held down they go on moving; every other key acts once. */
const REPEATS = ['j', 'l', 'arrowleft', 'arrowright', 'arrowup', 'arrowdown'];

/** Keys of the PLAYBACK screen. Space is not one of them: it always records. */
export function usePlaybackKeys(): void {
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || isTypingElement(e.target)) return;
      if (e.target instanceof HTMLSelectElement || document.querySelector('[role="dialog"]')) return;
      const takes = useTakeReviewStore.getState().tab === 'takes';
      const digit = digitOf(e);
      const key = e.key.toLowerCase();
      const act = (takes ? TAKE_KEYS : SHOW_KEYS)[key];
      if (digit === null && (!act || e.shiftKey)) return;
      // A slider that was used last keeps its arrow keys.
      if (e.target instanceof HTMLInputElement && e.target.type === 'range' && digit === null) return;
      e.preventDefault();
      if (e.repeat && !(digit === null && REPEATS.includes(key))) return;
      if (digit === null) act?.();
      else if (digit === 0) {
        if (takes) stopTake();
        else show().panicCutShow();
      } else if (e.shiftKey) (takes ? clearTakeCue : clearSongCue)(digit);
      else (takes ? takeCue : songCue)(digit);
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);
}
