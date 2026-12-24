import { useSyncExternalStore } from 'react';

function watch(changed: () => void) {
  window.addEventListener('resize', changed);
  return () => window.removeEventListener('resize', changed);
}

/** Is the window at least this wide (in the page's own pixels, so Windows scaling counts)? */
export function useMinWidth(px: number): boolean {
  return useSyncExternalStore(watch, () => window.innerWidth >= px);
}
