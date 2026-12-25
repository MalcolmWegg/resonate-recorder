import { useState } from 'react';
import type { AlwaysRecordStatus } from '../../ipc/commands';
import { ConfirmDialog } from '../common/ConfirmDialog';
import { NumberField } from '../common/NumberField';

const GB_PRESETS = [10, 25, 50, 100];

interface SpaceCapRowProps {
  maxGb: number;
  status: AlwaysRecordStatus | null;
  onChange: (maxGb: number) => void;
}

/** How much of the drive the safety tape may use. A cap below what is there deletes tape at once. */
export function SpaceCapRow({ maxGb, status, onChange }: SpaceCapRowProps) {
  const [asked, setAsked] = useState<number | null>(null);
  const used = status?.usedGb ?? 0;
  const pick = (gb: number) => (gb < used ? setAsked(gb) : onChange(gb));

  return (
    <div className="flex flex-wrap items-center justify-between gap-2 pt-1 border-t border-border-soft">
      <div className="flex flex-wrap items-center gap-1.5">
        <span className="text-text-muted">SPACE CAP (GB):</span>
        {GB_PRESETS.map((gb) => (
          <button
            key={gb}
            type="button"
            onClick={() => pick(gb)}
            className={`hw-key px-2 py-1 text-[10px] ${
              maxGb === gb ? 'border-border-active text-border-active' : 'text-text-secondary'
            }`}
          >
            {gb} GB
          </button>
        ))}
        <NumberField
          value={maxGb}
          min={1}
          max={2000}
          onApply={pick}
          ariaLabel="Always-Record Space Cap GB"
          className="w-20 bg-bg-inset border border-border-hard px-2 py-1 text-center text-text-primary tabular-nums"
        />
      </div>
      {status && (
        <div className="text-[10px] text-text-secondary tabular-nums">
          USED: {used.toFixed(2)} / {status.maxGb.toFixed(0)} GB (
          {Math.min(100, Math.round((used / Math.max(1, status.maxGb)) * 100))}% • {status.segmentCount} segs)
        </div>
      )}
      {asked !== null && (
        <ConfirmDialog
          title={`Only ${asked} GB of tape?`}
          message={`The tape has ${used.toFixed(1)} GB now. The oldest ${(used - asked).toFixed(1)} GB of it are deleted at once.`}
          confirmLabel={`DELETE, KEEP ${asked} GB`}
          onConfirm={() => {
            setAsked(null);
            onChange(asked);
          }}
          onCancel={() => setAsked(null)}
        />
      )}
    </div>
  );
}
