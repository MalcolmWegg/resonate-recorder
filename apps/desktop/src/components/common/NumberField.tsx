import { useState } from 'react';

interface NumberFieldProps {
  value: number | null;
  min: number;
  max: number;
  /** Digits after the point. */
  decimals?: number;
  onApply: (value: number) => void;
  ariaLabel: string;
  className: string;
  disabled?: boolean;
}

/**
 * Applied on Enter or when the field is left, never while typing: "100" passes through 1 and 10.
 * A number out of range is not taken, the field shows the old one again.
 */
export function NumberField({ value, min, max, decimals = 0, onApply, ariaLabel, className, disabled }: NumberFieldProps) {
  const [text, setText] = useState<string | null>(null);

  const apply = () => {
    const n = Number(Number(text).toFixed(decimals));
    if (text?.trim() && n >= min && n <= max && n !== value) onApply(n);
    setText(null);
  };

  return (
    <input
      type="number"
      min={min}
      max={max}
      step={decimals ? 'any' : 1}
      value={text ?? value ?? ''}
      disabled={disabled}
      placeholder="—"
      onChange={(e) => setText(e.target.value)}
      onBlur={apply}
      onKeyDown={(e) => {
        if (e.key === 'Enter') e.currentTarget.blur();
      }}
      aria-label={ariaLabel}
      className={className}
    />
  );
}
