/**
 * The page loads itself again after a fault that leaves nothing to show. The recorder does not
 * notice: the take goes on, and the new page shows it. At once at first, then slower and slower
 * (like `web_guard.rs`), so that a fault that comes back each time does not keep the computer busy.
 */

const KEY = 'rr.pageAgain';
const LATELY_MS = 60_000;
const SLOWEST_MS = 15_000;

/** For the tests. */
export const page = { reload: (): void => window.location.reload() };

let waiting: { again: number; at: number } | null = null;

function lately(now: number): number[] {
  try {
    const all: unknown = JSON.parse(window.sessionStorage.getItem(KEY) ?? '[]');
    return Array.isArray(all) ? all.filter((t): t is number => typeof t === 'number' && t <= now && now - t < LATELY_MS) : [];
  } catch {
    return [];
  }
}

/** How often the page has done so within the last minute. */
export function timesAgain(): number {
  return lately(Date.now()).length;
}

export function waitFor(times: number): number {
  return times <= 3 ? 200 : Math.min(times * 1000, SLOWEST_MS);
}

/** Returns when it will happen. A second fault on the way changes nothing. */
export function pageAgain(): number {
  if (waiting) return waiting.at;
  const now = Date.now();
  const all = [...lately(now), now];
  let wait = waitFor(all.length);
  try {
    window.sessionStorage.setItem(KEY, JSON.stringify(all));
  } catch {
    // It cannot be counted: slow from the first time on.
    wait = SLOWEST_MS;
  }
  waiting = { at: now + wait, again: window.setTimeout(pageAgainNow, wait) };
  return waiting.at;
}

export function pageAgainNow(): void {
  window.clearTimeout(waiting?.again);
  waiting = null;
  page.reload();
}
