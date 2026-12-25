import type { ReactNode } from 'react';

export const INPUT =
  'flex-1 min-w-0 px-2 min-h-[32px] bg-bg-inset border border-border-soft focus:border-border-active focus:outline-none text-xs text-text-primary';

export function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex items-center gap-2">
      <span className="w-24 shrink-0 truncate text-text-secondary" title={label}>
        {label}
      </span>
      {children}
    </div>
  );
}

interface ChoiceProps<T extends string> {
  label: string;
  value: T;
  options: Array<[T, string]>;
  onPick: (value: T) => void;
}

export function Choice<T extends string>({ label, value, options, onPick }: ChoiceProps<T>) {
  return (
    <div role="radiogroup" aria-label={label} className="flex items-center gap-1">
      {options.map(([v, text]) => (
        <button
          key={v}
          type="button"
          role="radio"
          aria-checked={v === value}
          onClick={() => onPick(v)}
          className={`hw-key px-2 min-h-[32px] text-[10px] ${
            v === value ? 'border-border-active text-border-active bg-bg-inset' : 'text-text-secondary'
          }`}
        >
          {text}
        </button>
      ))}
    </div>
  );
}
