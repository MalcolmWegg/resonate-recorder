import { useEffect } from 'react';
import {
  clearClipsAction,
  markFalseTakeAction,
  requestSafeCloseAction,
  startRecordingAction,
  stopRecordingAction,
  toggleRecordAction,
} from '../stores/actions';
import { useLayoutStore } from '../stores/layoutStore';
import { useSlateStore } from '../stores/slateStore';
import { useTransportStore } from '../stores/transportStore';

function isTypingElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || target.isContentEditable;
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
        toggleRecordAction();
        return;
      }

      if (ctrl && e.code === 'Space') {
        e.preventDefault();
        stopRecordingAction();
        return;
      }

      if (e.key === 'F9') {
        e.preventDefault();
        toggleRecordAction();
        return;
      }

      if (ctrl && !e.shiftKey && e.key.toLowerCase() === 'r') {
        e.preventDefault();
        startRecordingAction();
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
        markFalseTakeAction();
        return;
      }

      if (ctrl && !e.shiftKey && e.key.toLowerCase() === 'w') {
        e.preventDefault();
        useSlateStore.getState().toggleWildArmed();
        return;
      }

      if (ctrl && !e.shiftKey && e.key.toLowerCase() === 'n') {
        e.preventDefault();
        useSlateStore.getState().incTake();
        return;
      }

      if (ctrl && e.shiftKey && e.key.toLowerCase() === 'n') {
        e.preventDefault();
        useSlateStore.getState().decTake();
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
        requestSafeCloseAction();
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);
}
