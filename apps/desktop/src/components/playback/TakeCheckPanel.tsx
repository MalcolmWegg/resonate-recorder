import { useState } from 'react';
import { useTakeCheck } from '../../hooks/useTakeCheck';
import { cmdCheckTake, cmdSetTakeCheck, type CheckReport, type CheckWhen } from '../../ipc/takeCheck';
import { formatDur } from './cueFiles';

interface TakeCheckPanelProps {
  takeId: string;
  disabled: boolean;
  /** Listen to that track alone, from there. */
  onListen: (track: number, sec: number) => void;
}

/** Heard before the place, so it can be judged where it is. */
const LEAD_SECS = 1;
const MODES: { when: CheckWhen; label: string }[] = [
  { when: 'off', label: 'WHEN ASKED' },
  { when: 'after', label: 'AFTER EACH TAKE' },
  { when: 'rolling', label: 'WHILE IT ROLLS' },
];

function summary(r: CheckReport): string {
  const count = r.found.length + r.more;
  const what = count === 0 ? 'NOTHING FOUND.' : `${count} ${count === 1 ? 'PLACE' : 'PLACES'} TO LISTEN TO.`;
  const part = r.more > 0 ? ` ${r.found.length} ARE LISTED.` : '';
  return `${what}${part}${r.loudest ? ` LOUDEST: ${r.loudest}.` : ''}`;
}

/** Clips, dropouts, rumble, hum and reversed polarity in a take. Tap one to hear it. */
export function TakeCheckPanel({ takeId, disabled, onListen }: TakeCheckPanelProps) {
  const { check, look } = useTakeCheck(takeId);
  const [refused, setRefused] = useState('');
  const send = async (order: Promise<unknown>) => {
    setRefused(await order.then(() => '', (e) => (e instanceof Error ? e.message : String(e))));
    await look();
  };
  const now = check?.now?.takeId === takeId ? check.now : null;
  const report = check?.report ?? null;
  const reading = !report && (check?.waiting || now !== null);
  const said = () => {
    if (refused) return refused;
    if (reading) return `LISTENING… ${formatDur(now?.readSecs ?? 0)}`;
    if (report?.failed) return report.found.length ? `${report.failed}. ${summary(report)}` : report.failed;
    if (report) return summary(report);
    return 'Not checked yet: clips, dropouts, rumble, mains hum, reversed polarity.';
  };
  const bad = refused || report?.failed || report?.found.length;

  return (
    <div role="group" aria-label="Take Check" className="flex flex-col gap-1.5 bg-bg-panel border border-border-hard p-1.5 font-mono">
      <div className="flex flex-wrap items-center gap-1.5">
        <button type="button" disabled={disabled || reading} onClick={() => void send(cmdCheckTake(takeId))} className="hw-key min-h-[42px] px-3 text-xs disabled:opacity-40">
          {report ? 'CHECK AGAIN' : 'CHECK TAKE'}
        </button>
        <span role="status" className={`flex-1 min-w-[180px] text-[11px] ${bad ? 'text-status-warn' : 'text-text-secondary'}`}>
          {said()}
        </span>
        <span className="flex gap-1" role="group" aria-label="Check takes">
          {MODES.map((m) => (
            <button
              key={m.when}
              type="button"
              aria-pressed={check?.when === m.when}
              onClick={() => void send(cmdSetTakeCheck(m.when))}
              className={`hw-key min-h-[42px] px-2 text-[10px] ${check?.when === m.when ? 'border-border-active text-border-active' : 'text-text-secondary'}`}
            >
              {m.label}
            </button>
          ))}
        </span>
      </div>
      {!!report?.found.length && (
        <div className="flex flex-wrap gap-1 max-h-[96px] overflow-y-auto">
          {report.found.map((f, i) => (
            <button
              key={i}
              type="button"
              disabled={disabled}
              onClick={() => onListen(f.track, Math.max(0, f.sec - LEAD_SECS))}
              title={`Hear ${f.name} from ${LEAD_SECS} s before`}
              className="hw-key min-h-[42px] px-2 text-[11px] text-left tabular-nums"
            >
              <span className="block font-bold">
                {f.name} <span className="text-status-warn">{f.kind}</span>
              </span>
              <span className="block text-[10px] text-text-secondary">
                {f.kind === 'REVERSED' ? '' : `${f.tc || formatDur(f.sec)} • `}
                {f.detail}
              </span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
