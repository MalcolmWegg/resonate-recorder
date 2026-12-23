import { useEffect, useRef } from 'react';

/**
 * While a keypad is open the keyboard belongs to it. No key reaches the hotkeys behind it:
 * Space must not start a take while a scene is typed. F-keys and shortcuts still work.
 */
export function useKeypadKeys(open: boolean, onKey: (key: string) => void): void {
  const latest = useRef(onKey);
  latest.current = onKey;

  useEffect(() => {
    if (!open) return undefined;
    const onKeyDown = (e: KeyboardEvent) => {
      const named = e.key.length > 1;
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (named && !['Enter', 'Escape', 'Backspace'].includes(e.key)) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      latest.current(e.key);
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [open]);
}
