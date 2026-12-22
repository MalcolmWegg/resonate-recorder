import { useEffect, useState } from 'react';
import type { UbitsConfig } from '../../ipc/types';
import { useTcStore } from '../../stores/tcStore';
import { DigitField } from './DigitField';
import { formatUb } from './tcEntry';

const SOURCES: { id: UbitsConfig['source']; label: string; help: string }[] = [
  { id: 'auto', label: 'AUTO', help: 'Copies user bits from LTC. If LTC has none, uses the shoot date.' },
  { id: 'date', label: 'DATE', help: 'Always the shoot date.' },
  { id: 'roll', label: 'ROLL', help: 'The number in the roll name, e.g. S001 is 00 00 00 01.' },
  { id: 'custom', label: 'CUSTOM', help: 'Eight digits, 0–9 and A–F.' },
];
const DATE_FORMATS: { id: UbitsConfig['dateFormat']; label: string }[] = [
  { id: 'mmddyy', label: 'MM DD YY' },
  { id: 'ddmmyy', label: 'DD MM YY' },
  { id: 'yymmdd', label: 'YY MM DD' },
];

export function UserBitsSection() {
  const ubits = useTcStore((s) => s.ubits);
  const configure = useTcStore((s) => s.configure);
  const [custom, setCustom] = useState(ubits.custom);
  const [suffix, setSuffix] = useState(ubits.dateSuffix);
  useEffect(() => setCustom(ubits.custom), [ubits.custom]);
  useEffect(() => setSuffix(ubits.dateSuffix), [ubits.dateSuffix]);

  const usesDate = ubits.source === 'auto' || ubits.source === 'date';
  const key = 'hw-key min-h-[44px] px-2 text-xs';
  const on = 'bg-status-accent text-text-inverse border-status-accent';

  return (
    <section aria-label="User bits" className="flex flex-col gap-2">
      <span className="text-xs font-bold text-text-muted">USER BITS</span>
      <div className="grid grid-cols-4 gap-1.5">
        {SOURCES.map((s) => (
          <button
            key={s.id}
            type="button"
            aria-pressed={ubits.source === s.id}
            onClick={() => void configure({ ubits: { source: s.id } })}
            className={`${key} ${ubits.source === s.id ? on : ''}`}
          >
            {s.label}
          </button>
        ))}
      </div>
      <p className="text-xs text-text-secondary">{SOURCES.find((s) => s.id === ubits.source)?.help}</p>

      {usesDate && (
        <>
          <div className="grid grid-cols-3 gap-1.5">
            {DATE_FORMATS.map((f) => (
              <button
                key={f.id}
                type="button"
                aria-pressed={ubits.dateFormat === f.id}
                onClick={() => void configure({ ubits: { dateFormat: f.id } })}
                className={`${key} ${ubits.dateFormat === f.id ? on : ''}`}
              >
                {f.label}
              </button>
            ))}
          </div>
          <label className="flex items-center gap-2 text-xs text-text-secondary">
            <span className="flex-1">Last two digits (unit or cart number)</span>
            <input
              value={suffix}
              maxLength={2}
              onChange={(e) => setSuffix(e.target.value.toUpperCase().replace(/[^0-9A-F]/g, ''))}
              onBlur={() => {
                const next = suffix.padStart(2, '0');
                setSuffix(next);
                if (next !== ubits.dateSuffix) void configure({ ubits: { dateSuffix: next } });
              }}
              onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
              className="bg-bg-inset border border-border-hard px-2 py-2 w-14 text-center font-mono text-base font-bold text-text-primary"
            />
          </label>
        </>
      )}

      {ubits.source === 'custom' && (
        <>
          <DigitField
            label="Custom user bits"
            value={custom}
            hex
            format={formatUb}
            onChange={setCustom}
            onEnter={() => void configure({ ubits: { custom } })}
          />
          <button
            type="button"
            disabled={custom === ubits.custom}
            onClick={() => void configure({ ubits: { custom } })}
            className={`${key} ${on} disabled:opacity-40`}
          >
            SET USER BITS
          </button>
        </>
      )}
    </section>
  );
}
