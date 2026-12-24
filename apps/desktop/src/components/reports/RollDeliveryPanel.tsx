import { useCallback, useEffect, useState } from 'react';
import { cmdGetRollDelivery, cmdWriteRollLists } from '../../ipc/rollDelivery';
import type { RollDelivery, RollDrive, RollState } from '../../ipc/rollDelivery';
import { useSlateStore } from '../../stores/slateStore';
import { useTransportStore } from '../../stores/transportStore';
import { EjectKeys } from './EjectKeys';
import { WrapPackBar, useWrapPack } from './WrapPack';

const LOOK_EVERY_MS = 2000;

const when = (ms: number) =>
  new Date(ms).toLocaleString([], { dateStyle: 'short', timeStyle: 'short' });

function DriveLists({ d }: { d: RollDrive }) {
  return d.listedAtMs === null ? (
    <span className="text-status-warn">{d.label}: NO CHECKSUMS</span>
  ) : (
    <span className="text-status-ok">
      {d.label}: CHECKSUMS {when(d.listedAtMs)}
    </span>
  );
}

function RollRow({ r, active, locked, packing, onWrite, onPack }: {
  r: RollState;
  active: boolean;
  locked: boolean;
  packing: boolean;
  onWrite: () => void;
  onPack: () => void;
}) {
  const has = r.drives.some((d) => d.listedAtMs !== null);
  return (
    <li className="flex flex-wrap items-center justify-between gap-2 bg-bg-inset border border-border-hard px-2 py-1 font-mono text-[11px]">
      <span className="flex flex-wrap gap-x-3">
        <span className="font-bold text-text-primary">
          {r.roll}
          {active && ' (ACTIVE)'}
        </span>
        <span className="text-text-secondary">{r.takes === 1 ? '1 take' : `${r.takes} takes`}</span>
        {r.drives.map((d) => (
          <DriveLists key={d.label} d={d} />
        ))}
        {r.withoutBackup > 0 && (
          <span className="text-status-warn">{r.withoutBackup} WITHOUT BACKUP</span>
        )}
      </span>
      <span className="flex gap-1.5">
      <button
        type="button"
        onClick={onPack}
        disabled={locked || packing || r.drives.length === 0}
        className="hw-key px-2.5 min-h-[34px] text-[10px] font-mono disabled:opacity-40"
        aria-label={`Wrap pack of roll ${r.roll}`}
        title="The roll with its reports and checksums in one folder, on a drive you choose"
      >
        WRAP PACK…
      </button>
      <button
        type="button"
        onClick={onWrite}
        disabled={locked || r.waiting || r.drives.length === 0}
        className="hw-key px-2.5 min-h-[34px] text-[10px] font-mono disabled:opacity-40"
        aria-label={`Write reports and checksums of roll ${r.roll}`}
      >
        {r.waiting ? 'WAITING…' : has ? 'WRITE AGAIN' : 'WRITE REPORTS + CHECKSUMS'}
      </button>
      </span>
    </li>
  );
}

/** Which roll has its reports and checksum lists on which drive, and a key to write them. */
export function RollDeliveryPanel() {
  const [seen, setSeen] = useState<RollDelivery | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const recording = useTransportStore((s) => s.transport === 'recording');
  const active = useSlateStore((s) => s.roll);
  const pack = useWrapPack();

  const look = useCallback(async () => {
    try {
      setSeen(await cmdGetRollDelivery());
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  }, []);

  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    let gone = false;
    // The next question only after the answer: a hung drive must not collect them.
    const again = async () => {
      await look();
      if (!gone) timer = setTimeout(() => void again(), LOOK_EVERY_MS);
    };
    void again();
    return () => {
      gone = true;
      clearTimeout(timer);
    };
  }, [look]);

  if (!seen) return null;

  const write = async (roll: string) => {
    setProblem(null);
    try {
      await cmdWriteRollLists(roll);
      await look();
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <section
      aria-label="Roll delivery"
      className="shrink-0 bg-bg-panel border border-border-hard px-2.5 py-1.5 flex flex-col gap-1.5"
    >
      <div className="flex flex-wrap items-center justify-between gap-2 font-mono text-[11px]">
        <span className="text-text-secondary">
          ROLL DELIVERY: NEW ROLL writes the reports and checksums (.mhl, .sha256) of the closed roll
          to every drive.
        </span>
        <span role="status" className="text-status-accent">
          {seen.now ?? (recording && seen.rolls.some((r) => r.waiting) ? 'GOES ON AFTER THE TAKE' : '')}
        </span>
      </div>
      {problem && (
        <span role="alert" className="font-mono text-[11px] text-status-rec">
          {problem}
        </span>
      )}
      {seen.rolls.length > 0 && (
        <ul className="flex flex-col gap-1 max-h-[20vh] overflow-y-auto">
          {seen.rolls.map((r) => (
            <RollRow
              key={r.roll}
              r={r}
              active={r.roll === active}
              locked={recording}
              onWrite={() => void write(r.roll)}
              packing={pack.busy}
              onPack={() => void pack.make(r.roll)}
            />
          ))}
        </ul>
      )}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <EjectKeys locked={recording || pack.busy} />
        <WrapPackBar pack={pack} />
      </div>
    </section>
  );
}
