/**
 * What the screens remember: layout, cue points, pen marks, name templates. The recorder keeps
 * it, on this computer or, in STRICT NDA mode, on the recording drive (`show_settings.rs`).
 * Without the recorder (browser demo) the browser does.
 */
import { listen } from '@tauri-apps/api/event';
import { invokeBridge, isTauriRuntime } from '../ipc/daemonClient';

interface WindowItems {
  rev: number;
  items: Record<string, string>;
  /** Nothing was ever kept: hand over what an older version left in the window itself. */
  firstTime: boolean;
}

/** What another window has kept. */
interface NewsOfItems {
  from: string;
  rev: number;
  items: Record<string, string>;
}

const ME = Math.random().toString(36).slice(2);
const OURS = /^(resonate|rr)\./;
const SAVE_AFTER_MS = 300;
const RETRY_MS = 500;
/** A screen with its default layout is better than none. */
const PATIENCE_MS = 10_000;

/** `null`: the browser keeps it. */
let kept: { rev: number; items: Record<string, string> } | null = null;
/** Started without what is kept (`loadKept`): the show whose settings are left alone. */
let leftAlone: number | null = null;
let changed: Record<string, string> = {};
let timer: ReturnType<typeof setTimeout> | undefined;
const readers = new Map<string, Set<() => void>>();

const again = (): void => window.location.reload();

/** Send what has changed. */
export function flushKept(): void {
  clearTimeout(timer);
  if (!kept || leftAlone !== null || Object.keys(changed).length === 0) return;
  const items = changed;
  changed = {};
  // If it cannot be saved, the recorder says so itself.
  void invokeBridge('keep_window_items', { rev: kept.rev, items, from: ME }).catch(() => undefined);
}

/** Tells when another window has changed `key`. */
export function onKept(key: string, tell: () => void): () => void {
  const all = readers.get(key) ?? new Set();
  readers.set(key, all.add(tell));
  return () => void all.delete(tell);
}

/** Without this each window would save its own old copy over what the other one has done. */
function takeNews(news: NewsOfItems): void {
  if (!kept || news.from === ME || news.rev !== kept.rev) return;
  for (const [key, value] of Object.entries(news.items)) {
    // What was changed here meanwhile is newer.
    if (key in changed || kept.items[key] === value) continue;
    kept.items[key] = value;
    readers.get(key)?.forEach((tell) => tell());
  }
}

function leftByOlderVersion(): Record<string, string> {
  const store = window.localStorage;
  const keys = Array.from({ length: store?.length ?? 0 }, (_, i) => store.key(i) ?? '');
  return Object.fromEntries(keys.filter((k) => OURS.test(k)).map((k) => [k, store.getItem(k) ?? '']));
}

/** The screens run with their defaults, and what is kept stays as it is until the next start. */
export const isWithoutKept = (): boolean => leftAlone !== null;

/**
 * Before any store is made: they read what they need when they are loaded. `without`: the window
 * has failed again and again, perhaps because of what is kept.
 */
export async function loadKept(without = false): Promise<void> {
  if (!isTauriRuntime()) return;
  const end = Date.now() + PATIENCE_MS;
  void listen<NewsOfItems>('window-items', (e) => takeNews(e.payload)).catch(() => undefined);
  for (;;) {
    try {
      const got = await invokeBridge<WindowItems>('get_window_items');
      if (got && without) {
        leftAlone = got.rev;
        kept = { rev: -1, items: {} };
        return;
      }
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
  if (kept && rev !== undefined && (leftAlone ?? kept.rev) !== rev) {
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
