import { useEffect, useRef } from 'react';

const open: symbol[] = [];

/** Esc closes what was opened last, and only that. */
export function useEscape(shown: boolean, close: () => void): void {
  const latest = useRef(close);
  latest.current = close;

  useEffect(() => {
    if (!shown) return undefined;
    const me = Symbol('window');
    open.push(me);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.isComposing || open[open.length - 1] !== me) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      latest.current();
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => {
      window.removeEventListener('keydown', onKeyDown, true);
      open.splice(open.indexOf(me), 1);
    };
  }, [shown]);
}
