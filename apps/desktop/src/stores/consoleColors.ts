import { cmdGetConsoleColors, type ConsoleColor } from '../ipc/bridges';
import { isTauriRuntime } from '../ipc/daemonClient';
import { remember, remembered } from './remember';
import { useTracksStore } from './tracksStore';

/** The colours that came from the console: they follow it. One picked here stays. */
const KEY = 'resonate.consoleColors.v1';

export function showConsoleColors(all: ConsoleColor[]): void {
  const { tracks, setTrackColor } = useTracksStore.getState();
  const before = remembered<Record<number, string>>(KEY, {});
  const next = { ...before };
  for (const { track, color } of all) {
    const now = tracks.find((t) => t.index === track);
    if (!now || (now.customColor && now.customColor !== before[track])) continue;
    next[track] = color;
    if (now.customColor !== color) setTrackColor(track, color);
  }
  remember(KEY, next);
}

/** From the start of the window on. */
export async function followConsole(): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    const { listen } = await import('@tauri-apps/api/event');
    await listen<ConsoleColor[]>('console-colors', (e) => showConsoleColors(e.payload));
    const now = await cmdGetConsoleColors();
    if (now) showConsoleColors(now);
  } catch (err) {
    console.warn('No colours from the console:', err);
  }
}
