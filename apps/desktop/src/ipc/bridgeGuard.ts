const KEY = 'rr-bridge-reload';

/**
 * Seen once on Windows, on a launch right after installing: the page loaded without the desktop
 * bridge and showed demo values with a stopped clock. Reload once; if that does not help, say so.
 * Returns the message to show instead of the app, or null to carry on.
 */
export function guardDesktopBridge(
  loc: Pick<Location, 'hostname' | 'protocol' | 'reload'> = window.location,
  hasBridge = '__TAURI_INTERNALS__' in window,
): string | null {
  const packaged = loc.protocol === 'tauri:' || loc.hostname === 'tauri.localhost';
  if (!packaged || hasBridge) {
    sessionStorage.removeItem(KEY);
    return null;
  }
  if (!sessionStorage.getItem(KEY)) {
    sessionStorage.setItem(KEY, '1');
    loc.reload();
    return 'Starting…';
  }
  return 'Resonate Recorder could not connect to its audio engine. Close the app and open it again.';
}
