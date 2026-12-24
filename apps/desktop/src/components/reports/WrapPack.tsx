import { useState } from 'react';
import { cmdCancelWrapPack, cmdMakeWrapPack, cmdPickPackFolder } from '../../ipc/rollDelivery';

/** One wrap pack at a time, wherever the operator wants it. */
export function useWrapPack() {
  const [busy, setBusy] = useState(false);
  const [mono, setMono] = useState(false);
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null);

  const make = async (roll: string) => {
    setBusy(true);
    setSaid(null);
    try {
      const folder = await cmdPickPackFolder();
      if (folder) setSaid({ ok: true, text: (await cmdMakeWrapPack(roll, folder, mono)) ?? '' });
    } catch (e) {
      setSaid({ ok: false, text: `NO WRAP PACK: ${e instanceof Error ? e.message : String(e)}` });
    } finally {
      setBusy(false);
    }
  };
  return { busy, mono, setMono, said, make };
}

export function WrapPackBar({ pack }: { pack: ReturnType<typeof useWrapPack> }) {
  return (
    <div className="flex flex-wrap items-center gap-2 font-mono text-[11px] text-text-secondary">
      {pack.said && (
        <span role="alert" className={pack.said.ok ? 'text-status-ok' : 'text-status-warn'}>
          {pack.said.text}
        </span>
      )}
      {pack.busy ? (
        <button
          type="button"
          onClick={() => void cmdCancelWrapPack()}
          className="hw-key px-2.5 min-h-[34px] text-[10px] font-mono"
        >
          CANCEL WRAP PACK
        </button>
      ) : (
        <label className="flex items-center gap-1.5 min-h-[34px]">
          <input
            type="checkbox"
            aria-label="Separate mono files too"
            checked={pack.mono}
            onChange={(e) => pack.setMono(e.target.checked)}
          />
          WRAP PACK WITH SEPARATE MONO FILES TOO
        </label>
      )}
    </div>
  );
}
