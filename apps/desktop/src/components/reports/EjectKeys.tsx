import { useState } from 'react';
import { cmdEjectDrive } from '../../ipc/rollDelivery';
import type { RollDrive } from '../../ipc/rollDelivery';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';

type Label = RollDrive['label'];

/** Closes the open roll, reads it back, and lets go of the drive. */
export function EjectKeys({ locked }: { locked: boolean }) {
  const drives = useDiagnosticsStore((s) => s.drives);
  const [busy, setBusy] = useState<Label | null>(null);
  const [said, setSaid] = useState<{ drive: Label; ok: boolean; again: boolean; text: string } | null>(null);

  const eject = async (drive: Label, anyway: boolean) => {
    setBusy(drive);
    setSaid(null);
    try {
      const r = await cmdEjectDrive(drive, anyway);
      if (r) setSaid({ drive, ok: r.ejected, again: !r.ejected, text: r.text });
    } catch (e) {
      setSaid({ drive, ok: false, again: false, text: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="flex flex-wrap items-center gap-1.5 font-mono text-[11px]">
      {drives.map((d) => {
        const drive: Label = d.role === 'PRIMARY' ? 'MAIN' : 'BACKUP';
        const out = d.status === 'EJECTED';
        return (
          <button
            key={d.id}
            type="button"
            disabled={locked || busy !== null || out || d.status === 'FAULT'}
            onClick={() => void eject(drive, false)}
            className="hw-key px-2.5 min-h-[34px] text-[10px] font-mono disabled:opacity-40"
          >
            {out ? `${drive} EJECTED` : busy === drive ? `EJECTING ${drive}…` : `SAFE EJECT ${drive}`}
          </button>
        );
      })}
      {said && (
        <span role="alert" className={said.ok ? 'text-status-ok' : 'text-status-warn'}>
          {said.text}
        </span>
      )}
      {said?.again && (
        <button
          type="button"
          disabled={locked || busy !== null}
          onClick={() => void eject(said.drive, true)}
          className="hw-key px-2.5 min-h-[34px] text-[10px] font-mono border-status-warn text-status-warn disabled:opacity-40"
        >
          EJECT {said.drive} ANYWAY
        </button>
      )}
    </div>
  );
}
