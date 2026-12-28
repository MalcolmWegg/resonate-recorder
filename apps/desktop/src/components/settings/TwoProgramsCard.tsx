import { useEffect, useState } from 'react';
import { cmdGetTwoPrograms, cmdSetTwoPrograms, type TwoPrograms } from '../../ipc/twoPrograms';

/** Recorder and windows as two programs: one can crash without the other. */
export function TwoProgramsCard() {
  const [state, setState] = useState<TwoPrograms | null>(null);
  const [error, setError] = useState<string | null>(null);

  const ask = (what: Promise<TwoPrograms | null>) =>
    what
      .then((s) => {
        setState(s);
        setError(null);
      })
      .catch((e) => setError(String(e)));
  useEffect(() => void ask(cmdGetTwoPrograms()), []);

  if (!state) return null;
  const { running, wanted } = state;
  return (
    <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2 font-mono text-xs">
      <div className="flex items-center justify-between gap-2">
        <span className="font-bold text-border-active uppercase">RECORDER AND WINDOW APART</span>
        <button
          type="button"
          role="switch"
          aria-checked={wanted}
          aria-label="Recorder and window apart"
          onClick={() => void ask(cmdSetTwoPrograms(!wanted))}
          className={`hw-key px-3 min-h-[38px] text-[11px] ${wanted ? 'border-status-ok text-status-ok' : 'text-text-secondary'}`}
        >
          {wanted ? 'ON' : 'OFF'}
        </button>
      </div>
      <div className="text-text-secondary">
        The recorder and its window run as two programs. If the window crashes or hangs, the take goes on
        and a new window opens. If the recorder crashes, the window starts it again, and a take that was
        rolling goes on by itself in a new take. On Windows and Linux this is the usual way: turn it
        off only if the app does not run well with it. On a Mac nobody has tried it yet.
      </div>
      {running !== wanted && (
        <div role="status" className="text-status-warn">
          {wanted ? 'ON' : 'OFF'} FROM THE NEXT START OF THE APP
        </div>
      )}
      {error && <div role="alert" className="text-status-rec">{error}</div>}
    </div>
  );
}
