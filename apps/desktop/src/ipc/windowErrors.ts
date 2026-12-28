/**
 * Faults in the window that nobody has caught. The recorder keeps them in its log file; a recorder
 * that cannot do so yet refuses, and that is all right.
 *
 * What is written may be sent to somebody else, so nothing of the show gets into it: of an error
 * only its kind and its place in the program are kept, and the text only where the browser itself
 * has written it (it then speaks of the program, not of what is in it).
 */
import { invokeBridge } from './daemonClient';

const SAME_AGAIN_MS = 60_000;
const MOST_A_MINUTE = 20;

let lately: Array<{ at: number; message: string }> = [];

/** Errors with these names come from the browser. A SyntaxError would show the text it read. */
const BY_THE_BROWSER = /^(TypeError|ReferenceError|RangeError)$/;

function placeOf(stack: string | undefined): string {
  const places = [...(stack ?? '').matchAll(/([\w.-]+\.(?:m?js|tsx?))(?:\?[^\s:)]*)?:(\d+):(\d+)/g)];
  return places.slice(0, 4).map((p) => `${p[1]}:${p[2]}:${p[3]}`).join(' < ');
}

export function describeError(err: unknown): string {
  if (!(err instanceof Error)) return `${typeof err} instead of an error (its text is not kept)`;
  const react = /^Minified React error (#\d+)/.exec(err.message)?.[1];
  const text = BY_THE_BROWSER.test(err.name) ? err.message.slice(0, 200) : react ? `React ${react}` : 'text not kept';
  return [`${err.name}: ${text}`, placeOf(err.stack)].filter(Boolean).join(' at ');
}

/** `where`: the part of the window, in our own words. */
export function noteWindowError(where: string, err: unknown): void {
  console.error(where, err);
  const message = `${where}: ${describeError(err)}`;
  const now = Date.now();
  lately = lately.filter((e) => now - e.at < SAME_AGAIN_MS);
  if (lately.length >= MOST_A_MINUTE || lately.some((e) => e.message === message)) return;
  lately.push({ at: now, message });
  void invokeBridge('note_window_error', { message }).catch(() => undefined);
}

/** From the start of the page on. */
export function watchForErrors(): void {
  window.addEventListener('error', (e) => {
    // Not a fault: the browser puts the rest off to the next picture.
    if (/^ResizeObserver loop/.test(e.message)) return;
    noteWindowError('not caught', e.error ?? new Error());
  });
  window.addEventListener('unhandledrejection', (e) => noteWindowError('not caught (promise)', e.reason));
}

/** Test helper. */
export function forgetWindowErrors(): void {
  lately = [];
}
