import { useEffect } from 'react';
import {
  clearClipsAction,
  requestSafeCloseAction,
  startRecordingAction,
  stopRecordingAction,
  toggleRecordAction,
} from '../stores/actions';
import { closeWindow } from '../ipc/appWindow';
import type { ActiveView } from '../ipc/types';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useLayoutStore } from '../stores/layoutStore';
import type { TalkKeyId } from '../stores/outputMatrixStore';
import { useSlateStore } from '../stores/slateStore';
import { pressFalseTake } from '../stores/falsePress';
import { pressRestartDriver } from '../stores/restartDriver';
import { dropHeldTalk, pressTalk, releaseTalk } from '../stores/talkPress';
import { useTakesStore } from '../stores/takesStore';
import { spaceTap } from '../stores/spaceStop';
import { useTransportStore } from '../stores/transportStore';

/** Ctrl + 1-7: the screens in the order of the keys at the top. */
const SCREENS: ActiveView[] = ['cart', 'mixer', 'sides', 'patchbay', 'playback', 'reports', 'settings'];

/** Ctrl + Shift + letter. */
const SHIFTED: Record<string, (() => void) | undefined> = {
  c: () => {
    const last = useTakesStore.getState().takes[0];
    if (last) useTakesStore.getState().toggleCircle(last.id);
  },
  s: () => useIntelligenceStore.getState().toggleSidesDrawer(),
  a: () => useIntelligenceStore.getState().toggleAutoFollow(),
  d: pressRestartDriver,
};

/** Q62: tap = latch, hold = push-to-talk. */
const TALK_KEYS: Record<string, TalkKeyId | undefined> = { F7: 'private_line', F8: 'slate' };

/** Sliders, checkboxes and lists are not typed into: Space must still roll after using one. */
const NOT_TYPED = ['range', 'checkbox', 'radio', 'button', 'file', 'color'];

/** The slate of a take in progress is fixed. */
const rolling = () => useTransportStore.getState().transport === 'recording';

export function isTypingElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target instanceof HTMLInputElement) return !NOT_TYPED.includes(target.type);
  return target.tagName === 'TEXTAREA' || target.isContentEditable;
}

/** Global hotkey listener honoring Q26 (bare Space disabled while typing; modifiers always active). */
export function useHotkeys(): void {
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const typing = isTypingElement(e.target);
      const ctrl = e.ctrlKey || e.metaKey;

      if (e.key === 'Escape' && useLayoutStore.getState().shortcutsOpen) {
        e.preventDefault();
        useLayoutStore.getState().setShortcutsOpen(false);
        return;
      }

      if (e.key === 'F1' || (e.key === '?' && !typing && !ctrl && !e.altKey)) {
        e.preventDefault();
        useLayoutStore.getState().toggleShortcutsOpen();
        return;
      }

      if (e.code === 'Space' && !ctrl && !e.altKey && !e.shiftKey) {
        if (typing) return;
        e.preventDefault();
        // A held key repeats: it must not start and stop take after take.
        if (!e.repeat) spaceTap(e.timeStamp);
        return;
      }

      if (ctrl && e.code === 'Space') {
        e.preventDefault();
        stopRecordingAction();
        return;
      }

      const talk = TALK_KEYS[e.key];
      if (talk) {
        e.preventDefault();
        pressTalk(talk);
        return;
      }

      if (e.key === 'F9') {
        e.preventDefault();
        if (!e.repeat) toggleRecordAction();
        return;
      }

      if (ctrl && !e.shiftKey && e.key.toLowerCase() === 'r') {
        e.preventDefault();
        startRecordingAction();
        return;
      }

      // Behind the guest lock nothing else changes: only rolling, stopping and talking work.
      if (useLayoutStore.getState().guestLocked) {
        if (ctrl || e.altKey) e.preventDefault();
        return;
      }

      if (ctrl && e.shiftKey && e.key.toLowerCase() === 'r') {
        e.preventDefault();
        useLayoutStore.getState().setReportModalOpen(true);
        return;
      }

      if (ctrl && !e.shiftKey && e.key.toLowerCase() === 'p') {
        e.preventDefault();
        useTransportStore.getState().togglePreRoll();
        return;
      }

      if (ctrl && !e.shiftKey && e.key.toLowerCase() === 'f') {
        e.preventDefault();
        if (!e.repeat) pressFalseTake();
        return;
      }

      if (ctrl && !e.shiftKey && e.key.toLowerCase() === 'w') {
        e.preventDefault();
        if (!e.repeat && !rolling()) useSlateStore.getState().toggleWildArmed();
        return;
      }

      if (ctrl && !e.shiftKey && e.key.toLowerCase() === 'n') {
        e.preventDefault();
        if (!rolling()) useSlateStore.getState().incTake();
        return;
      }

      if (ctrl && e.shiftKey && e.key.toLowerCase() === 'n') {
        e.preventDefault();
        if (!rolling()) useSlateStore.getState().decTake();
        return;
      }

      // By the place of the key: Ctrl + Alt is AltGr, which types a character.
      const screen = /^Digit([1-7])$/.exec(e.code);
      if (ctrl && !e.shiftKey && !e.altKey && screen) {
        e.preventDefault();
        useLayoutStore.getState().setActiveView(SCREENS[Number(screen[1]) - 1]);
        return;
      }

      if (ctrl && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'b') {
        e.preventDefault();
        if (!e.repeat) useLayoutStore.getState().toggleTakeBrowser();
        return;
      }

      const shifted = ctrl && e.shiftKey && !e.altKey ? SHIFTED[e.key.toLowerCase()] : undefined;
      if (shifted) {
        e.preventDefault();
        if (!e.repeat) shifted();
        return;
      }

      if (e.altKey && !ctrl && e.key.toLowerCase() === 'c') {
        e.preventDefault();
        clearClipsAction();
        return;
      }

      if (ctrl && e.key === ',') {
        e.preventDefault();
        useLayoutStore.getState().setActiveView('settings');
        return;
      }

      if (ctrl && !e.shiftKey && e.key.toLowerCase() === 'm') {
        e.preventDefault();
        useLayoutStore.getState().toggleMeterOrientation();
        return;
      }

      if (ctrl && !e.shiftKey && e.key.toLowerCase() === 'q') {
        e.preventDefault();
        if (requestSafeCloseAction()) void closeWindow().catch(() => null);
      }
    };

    const onKeyUp = (e: KeyboardEvent) => {
      const talk = TALK_KEYS[e.key];
      if (talk) releaseTalk(talk);
    };

    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('keyup', onKeyUp);
    window.addEventListener('blur', dropHeldTalk);
    return () => {
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('keyup', onKeyUp);
      window.removeEventListener('blur', dropHeldTalk);
    };
  }, []);
}
