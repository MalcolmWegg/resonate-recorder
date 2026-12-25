import { listen } from '@tauri-apps/api/event';
import { invokeBridge, isTauriRuntime } from './daemonClient';

/** A driver that blocks the computer longer than a recording likes. */
export interface DriverCulprit {
  driver: string;
  /** "Wi-Fi", "Intel graphics"; empty if not known. */
  whose: string;
  longestUs: number;
  /** How often it blocked for 0.5 ms or longer. */
  overLimit: number;
  advice: string;
}

export interface DriverVerdict {
  secs: number;
  /** The longest block of all, also when it is harmless. */
  longestUs: number;
  eventsLost: number;
  /** The worst first. Empty = the drivers are fine. */
  culprits: DriverCulprit[];
}

/** Only Windows can say which driver blocks. */
export const canCheckDrivers = () => isTauriRuntime() && /Windows/.test(navigator.userAgent);

/** Asks Windows for permission, measures, and answers at the end. `started` gets the seconds. */
export async function cmdMeasureDrivers(started: (secs: number) => void) {
  const stop = await listen<number>('driver-check-started', (e) => started(e.payload));
  try {
    return await invokeBridge<DriverVerdict>('measure_drivers');
  } finally {
    stop();
  }
}
export const cmdStopMeasuringDrivers = () => invokeBridge<void>('stop_measuring_drivers');
