import { useEffect } from 'react';
import { startCompanionSidesSync } from '../ipc/companionSides';
import { startSidesMirror } from '../ipc/sidesMirror';
import { restoreSidesSession, startSidesPersistence, WINDOW_ORIGIN } from '../ipc/sidesSession';

/**
 * Sides session lifetime: the main window restores the saved script, cues, PDF and take
 * transcripts at start and saves changes into the project folder; both windows mirror the
 * live Sides state so the pop-out shows the same script; the main window also keeps the
 * LAN companion on the live scene.
 */
export function useSidesSession(): void {
  useEffect(() => {
    if (WINDOW_ORIGIN === 'main') void restoreSidesSession();
    const stopSaving = startSidesPersistence();
    const stopMirror = startSidesMirror();
    const stopCompanion = startCompanionSidesSync();
    return () => {
      stopSaving();
      stopMirror();
      stopCompanion();
    };
  }, []);
}
