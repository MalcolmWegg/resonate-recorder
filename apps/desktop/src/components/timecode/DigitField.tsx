import { digitsFrom, popDigit, pushDigit } from './tcEntry';

interface Props {
  label: string;
  /** Fixed-length digits; its length sets how many the field holds. */
  value: string;
  hex?: boolean;
  format: (digits: string) => string;
  onChange: (digits: string) => void;
  onEnter?: () => void;
}

const DEC = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '0'];
const HEX = ['A', 'B', 'C', 'D', 'E', 'F'];

/** Number entry for touch and keyboard: digits fill from the right. */
export function DigitField({ label, value, hex = false, format, onChange, onEnter }: Props) {
  const keys = hex ? [...DEC, ...HEX] : DEC;
  const key = 'hw-key min-h-[40px] min-w-0 font-mono text-base';
  return (
    <div className="flex flex-col gap-1.5">
      <input
        aria-label={label}
        value={format(value)}
        readOnly
        inputMode="none"
        onKeyDown={(e) => {
          if (e.ctrlKey || e.metaKey || e.altKey) return;
          if (e.key.length === 1 && keys.includes(e.key.toUpperCase())) {
            onChange(pushDigit(value, e.key));
          } else if (e.key === 'Backspace') {
            onChange(popDigit(value));
          } else if (e.key === 'Enter') {
            onEnter?.();
          }
        }}
        onPaste={(e) => {
          const d = digitsFrom(e.clipboardData.getData('text'), value.length, hex);
          if (d) onChange(d);
        }}
        className="bg-bg-inset border border-border-active px-3 py-2 font-mono text-2xl font-bold text-text-primary tabular-nums w-full"
      />
      <div className={`grid gap-1 ${hex ? 'grid-cols-6' : 'grid-cols-4'}`}>
        {keys.map((k) => (
          <button key={k} type="button" onClick={() => onChange(pushDigit(value, k))} className={key}>
            {k}
          </button>
        ))}
        <button
          type="button"
          aria-label={`${label}: backspace`}
          onClick={() => onChange(popDigit(value))}
          className={key}
        >
          ⌫
        </button>
        <button
          type="button"
          aria-label={`${label}: clear`}
          onClick={() => onChange('0'.repeat(value.length))}
          className={`${key} text-status-warn`}
        >
          CLR
        </button>
      </div>
    </div>
  );
}
