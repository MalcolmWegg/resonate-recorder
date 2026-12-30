import { useCallback, useEffect, useState } from 'react';
import { cmdGetTestMinute, cmdStartTestMinute, cmdStopTestMinute } from '../../ipc/commands';
import type { PreflightItem, TestMinuteState } from '../../ipc/types';
import { PreflightItems } from './PreflightItems';

const LOOK_EVERY_MS = 1000;

const named = (items: PreflightItem[], status: PreflightItem['status']) =>
  items.filter((i) => i.status === status).map((i) => i.label);

/** What the minute has shown, in one line. */
function verdict(test: TestMinuteState): { text: string; color: string } | null {
  if (test.running) return { text: `TESTING ${test.secs} / ${test.ofSecs} s`, color: 'text-status-warn' };
  if (test.ended) return { text: `NO RESULT: ${test.ended}`, color: 'text-status-warn' };
  if (!test.report) return null;
  const { items } = test.report;
  const bad = named(items, 'Fail');
  if (bad.length > 0) return { text: `NOT READY: ${bad.join(' · ')}`, color: 'text-status-rec' };
  const weak = named(items, 'Warn');
  if (weak.length > 0) return { text: `READY, BUT LOOK AT: ${weak.join(' · ')}`, color: 'text-status-warn' };
  return { text: 'READY', color: 'text-status-ok' };
}

/** Records for a minute what the next take would, on the same drives, and tells how it went. */
export function TestMinute() {
  const [test, setTest] = useState<TestMinuteState | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState(true);

  const ask = useCallback(async (command: () => Promise<TestMinuteState | null>) => {
    try {
      const now = await command();
      if (now) setTest(now);
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const running = test?.running ?? false;
  useEffect(() => {
    // Also one that was started before this page was opened.
    void ask(cmdGetTestMinute);
    if (!running) return undefined;
    const timer = window.setInterval(() => void ask(cmdGetTestMinute), LOOK_EVERY_MS);
    return () => window.clearInterval(timer);
  }, [ask, running]);

  const said = test && verdict(test);
  const items = test?.report?.items ?? [];

  return (
    <div className="flex flex-col gap-1.5 pt-1.5 border-t border-border-soft">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="flex-1 min-w-0 font-mono text-[11px] text-text-secondary">
          {said ? (
            <span role="status" className={`font-bold ${said.color}`}>
              {said.text}
            </span>
          ) : (
            'Before the first take: a minute of sound on the real tracks and drives. The test files are removed again.'
          )}
        </span>
        <div className="flex items-center gap-1.5">
          {!running && items.length > 0 && (
            <button
              type="button"
              aria-expanded={open}
              onClick={() => setOpen((v) => !v)}
              className="hw-key px-3 min-h-[34px] text-[11px] font-mono text-text-secondary"
            >
              {open ? 'HIDE TEST' : 'SHOW TEST'}
            </button>
          )}
          <button
            type="button"
            onClick={() => void ask(running ? cmdStopTestMinute : cmdStartTestMinute)}
            className="hw-key px-3 min-h-[34px] text-[11px] font-mono"
          >
            {running ? 'STOP TEST' : 'RUN ONE-MINUTE TEST'}
          </button>
        </div>
      </div>
      {error && (
        <div role="alert" className="border border-status-rec text-status-rec px-2 py-1 font-mono text-[11px]">
          {error}
        </div>
      )}
      {open && !running && items.length > 0 && <PreflightItems items={items} />}
    </div>
  );
}
