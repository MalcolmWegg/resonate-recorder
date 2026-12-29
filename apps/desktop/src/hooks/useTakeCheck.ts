import { useCallback, useEffect, useState } from 'react';
import { cmdGetTakeCheck, type TakeCheck } from '../ipc/takeCheck';

const LOOK_EVERY_MS = 1200;

/** What the recorder has found in this take up to now. */
export function useTakeCheck(takeId: string | null): { check: TakeCheck | null; look: () => Promise<void> } {
  const [check, setCheck] = useState<TakeCheck | null>(null);
  const look = useCallback(async () => {
    const next = await cmdGetTakeCheck(takeId).catch(() => null);
    // The same as before: nothing has to be drawn again.
    if (next) setCheck((old) => (JSON.stringify(old) === JSON.stringify(next) ? old : next));
  }, [takeId]);
  useEffect(() => {
    void look();
    const timer = window.setInterval(() => void look(), LOOK_EVERY_MS);
    return () => window.clearInterval(timer);
  }, [look]);
  return { check, look };
}
