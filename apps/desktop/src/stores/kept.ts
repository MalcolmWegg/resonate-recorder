/**
 * What the screens remember: layout, cue points, pen marks, name templates. The recorder keeps
 * it, on this computer or, in STRICT NDA mode, on the recording drive (`show_settings.rs`).
 * Without the recorder (browser demo) the browser does.
 */
import { invokeBridge, isTauriRuntime } from '../ipc/daemonClient';

interface WindowItems {
  rev: number;
  items: Record<string, string>;
  /** Nothing was ever kept: hand over what an older version left in the window itself. */
  firstTime: boolean;
}

const OURS = /^(resonate|rr)\./;
const SAVE_AFTER_MS = 300;
const RETRY_MS = 500;
/** A screen with its default layout is better than none. */
const PATIENCE_MS = 10_000;

/** `null`: the browser keeps it. */
let kept: { rev: number; items: Record<string, string> } | null = null;
let changed: Record<string, string> = {};
let timer: ReturnType<typeof setTimeout> | undefined;

const again = (): void => window.location.reload();

/** Send what has changed. */
export function flushKept(): void {
  clearTimeout(timer);
  if (!kept || Object.keys(changed).length === 0) return;
  const items = changed;
  changed = {};
  // If it cannot be saved, the recorder says so itself.
  void invokeBridge('keep_window_items', { rev: kept.rev, items }).catch(() => undefined);
}

function leftByOlderVersion(): Record<string, string> {
  const store = window.localStorage;
  const keys = Array.from({ length: store?.length ?? 0 }, (_, i) => store.key(i) ?? '');
  return Object.fromEntries(keys.filter((k) => OURS.test(k)).map((k) => [k, store.getItem(k) ?? '']));
}

/** Before any store is made: they read what they need when they are loaded. */
export async function loadKept(): Promise<void> {
  if (!isTauriRuntime()) return;
  const end = Date.now() + PATIENCE_MS;
  for (;;) {
    try {
      const got = await invokeBridge<WindowItems>('get_window_items');
      if (got) {
        kept = { rev: got.rev, items: got.firstTime ? leftByOlderVersion() : got.items };
        if (got.firstTime) changed = { ...kept.items };
        flushKept();
        window.addEventListener('pagehide', flushKept);
        return;
      }
    } catch {
      // The recorder is still starting.
    }
    if (Date.now() > end) {
      // Never write the defaults over what is really kept.
      kept = { rev: -1, items: {} };
      return;
    }
    await new Promise((r) => setTimeout(r, RETRY_MS));
  }
}

/** The recorder says which show's settings are in force. Another one: start this screen again. */
export function followShow(rev: number | undefined): void {
  if (kept && rev !== undefined && kept.rev !== rev) {
    changed = {};
    clearTimeout(timer);
    kept = { ...kept, rev };
    again();
  }
}

/** Nothing of it may stay in the window itself (STRICT NDA). */
export function clearBrowserCopy(): void {
  Object.keys(leftByOlderVersion()).forEach((k) => window.localStorage.removeItem(k));
}

export function readKept(key: string): string | null {
  if (kept) return kept.items[key] ?? null;
  try {
    return window.localStorage?.getItem(key) ?? null;
  } catch {
    return null;
  }
}

export function keep(key: string, value: string): void {
  if (kept) {
    if (kept.items[key] === value) return;
    kept.items[key] = value;
    changed[key] = value;
    clearTimeout(timer);
    timer = setTimeout(flushKept, SAVE_AFTER_MS);
    return;
  }
  try {
    window.localStorage?.setItem(key, value);
  } catch {
    // Storage is full or blocked: it still works until the app closes
  }
}
