import { useState } from 'react';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';
import { useLayoutStore } from '../../stores/layoutStore';

/** Q66: Launches straight into Cart; shows compact first-run setup card ONLY if no Primary Folder is configured. */
export function FirstRunSetupCard() {
  const [dismissed, setDismissed] = useState(false);
  const primaryPath = useDiagnosticsStore((s) => s.drives[0]?.path ?? '');
  const setActiveView = useLayoutStore((s) => s.setActiveView);

  if (dismissed || primaryPath.trim().length > 0) return null;

  return (
    <div
      role="region"
      aria-label="First-Run Quick Setup"
      className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 bg-bg-panel border-b border-status-warn font-mono text-xs"
    >
      <div className="text-status-warn font-bold">
        QUICK SETUP: Select your Audio Interface & Primary Recording Folder before rolling.
      </div>
      <div className="flex items-center gap-1.5">
        <button
          type="button"
          onClick={() => setActiveView('settings')}
          className="hw-key px-2.5 py-1 text-[11px] border-border-active text-border-active"
        >
          OPEN SETUP
        </button>
        <button
          type="button"
          onClick={() => setDismissed(true)}
          className="hw-key px-2 py-1 text-[11px] text-text-muted"
        >
          DISMISS
        </button>
      </div>
    </div>
  );
}
