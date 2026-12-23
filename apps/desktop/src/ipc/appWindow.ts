import { getCurrentWindow } from '@tauri-apps/api/window';
import { isTauriRuntime } from './daemonClient';

/** Close the window like its X does; the recorder still refuses while a take rolls. */
export async function closeWindow(): Promise<void> {
  if (isTauriRuntime()) await getCurrentWindow().close();
}
