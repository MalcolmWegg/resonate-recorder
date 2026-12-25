import { create } from 'zustand';
import { cmdGetRadio, type TrackRadio } from '../ipc/bridges';
import { isTauriRuntime } from '../ipc/daemonClient';

interface RadioState {
  byTrack: Record<number, TrackRadio>;
}

/** The radio mics as their receivers tell. Empty as long as no receiver is set up. */
export const useRadioStore = create<RadioState>(() => ({ byTrack: {} }));

export function showRadio(all: TrackRadio[]): void {
  useRadioStore.setState({ byTrack: Object.fromEntries(all.map((r) => [r.track, r])) });
}

/** From the start of the window on. */
export async function followRadio(): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    const { listen } = await import('@tauri-apps/api/event');
    await listen<TrackRadio[]>('radio', (e) => showRadio(e.payload));
    const now = await cmdGetRadio();
    if (now) showRadio(now);
  } catch (err) {
    console.warn('No news from the radio mics:', err);
  }
}
