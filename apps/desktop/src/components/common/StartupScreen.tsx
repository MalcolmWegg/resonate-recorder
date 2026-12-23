import { useEffect, useState } from 'react';

const SLOW_MS = 15_000;

/** Shown until the engine answers, so the cart never displays values that are not real. */
export function StartupScreen() {
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    const t = window.setTimeout(() => setSlow(true), SLOW_MS);
    return () => window.clearTimeout(t);
  }, []);
  return (
    <div
      role="status"
      className="h-screen w-screen flex flex-col items-center justify-center gap-2 bg-bg-base text-text-primary text-sm"
    >
      <span>Starting…</span>
      {slow && (
        <span className="text-status-warn">
          The recorder engine has not answered yet. If this stays, close the app and open it again.
        </span>
      )}
    </div>
  );
}
