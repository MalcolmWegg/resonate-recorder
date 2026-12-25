import { keep, readKept } from './kept';

/** Small screen settings that are kept from one start to the next. */
export function remembered<T>(key: string, fallback: T): T {
  try {
    const raw = readKept(key);
    return raw ? (JSON.parse(raw) as T) : fallback;
  } catch {
    return fallback;
  }
}

export function remember(key: string, value: unknown): void {
  keep(key, JSON.stringify(value));
}
