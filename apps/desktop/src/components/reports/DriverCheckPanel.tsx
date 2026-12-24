import { useEffect, useState } from 'react';
import { canCheckDrivers } from '../../ipc/driverCheck';
import type { DriverCulprit, DriverVerdict } from '../../ipc/driverCheck';
import { useDriverCheckStore } from '../../stores/driverCheckStore';
import { useTransportStore } from '../../stores/transportStore';

const ms = (us: number) => `${(us / 1000).toFixed(1)} ms`;

function useSecondsLeft(endsAt: number, running: boolean) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!running) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(timer);
  }, [running, endsAt]);
  return Math.max(0, Math.ceil((endsAt - now) / 1000));
}

function Culprit({ c }: { c: DriverCulprit }) {
  return (
    <li className="bg-bg-inset border border-status-warn px-2 py-1.5 font-mono text-xs">
      <div className="font-bold text-text-primary">
        Longest block {ms(c.longestUs)} by {c.driver}
        {c.whose && ` (${c.whose})`}, {c.overLimit === 1 ? 'once' : `${c.overLimit} times`} 0.5 ms or longer.
      </div>
      <div className="text-[11px] text-text-secondary">{c.advice}</div>
    </li>
  );
}

function Verdict({ v }: { v: DriverVerdict }) {
  return (
    <div role="status" className="flex flex-col gap-1.5 font-mono text-[11px]">
      {v.culprits.length === 0 ? (
        <span className="text-status-ok">
          The drivers are fine. Longest block in {v.secs} s: {ms(v.longestUs)}.
        </span>
      ) : (
        <>
          <span className="text-text-secondary">Measured for {v.secs} s. The worst comes first.</span>
          <ol className="flex flex-col gap-1.5 max-h-[26vh] overflow-y-auto">
            {v.culprits.map((c) => (
              <Culprit key={c.driver} c={c} />
            ))}
          </ol>
        </>
      )}
      {v.eventsLost > 0 && (
        <span className="text-status-warn">
          Windows left some of it out, so a longer block may be missing. Measure again.
        </span>
      )}
    </div>
  );
}

/** Names the Windows driver that blocks the computer longest. Never while recording. */
export function DriverCheckPanel() {
  const { phase, endsAt, verdict, problem, start, stop } = useDriverCheckStore();
  const recording = useTransportStore((s) => s.transport === 'recording');
  const left = useSecondsLeft(endsAt, phase === 'measuring');
  if (!canCheckDrivers()) return null;

  const measuring = phase === 'measuring' && left > 0;
  const says =
    phase === 'asking'
      ? 'WAITING FOR WINDOWS…'
      : phase !== 'idle'
        ? measuring
          ? `MEASURING, ${left} S LEFT`
          : 'READING THE RESULT…'
        : recording
          ? 'NOT WHILE RECORDING'
          : 'FIND WHAT STUTTERS';

  return (
    <section
      aria-label="Find what stutters"
      className="shrink-0 bg-bg-panel border border-border-hard px-2.5 py-1.5 flex flex-col gap-1.5"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="flex-1 min-w-0 font-mono text-[11px] text-text-secondary">
          {phase === 'asking'
            ? 'Windows asks for permission now: say yes. No question to be seen? Click the shield in the taskbar.'
            : 'Finds the Windows driver that blocks the computer longest. Takes one minute. Windows asks for permission first: say yes.'}
        </span>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => void start()}
            disabled={recording || phase !== 'idle'}
            className="hw-key px-3 min-h-[34px] text-[11px] font-mono"
          >
            {says}
          </button>
          {measuring && (
            <button
              type="button"
              onClick={stop}
              aria-label="Stop measuring"
              className="hw-key px-3 min-h-[34px] text-[11px] font-mono border-status-warn text-status-warn"
            >
              STOP
            </button>
          )}
        </div>
      </div>
      {problem && (
        <div role="alert" className="border border-status-warn text-status-warn px-2 py-1 font-mono text-[11px]">
          {problem}.
        </div>
      )}
      {verdict && <Verdict v={verdict} />}
    </section>
  );
}
