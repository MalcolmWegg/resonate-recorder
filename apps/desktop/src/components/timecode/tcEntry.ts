/** Keypad entry fills from the right, like a camera's TC preset: `1` `0` -> `00:00:00:10`. */
export function pushDigit(value: string, key: string): string {
  return (value + key.toUpperCase()).slice(-value.length);
}

export function popDigit(value: string): string {
  return `0${value.slice(0, -1)}`;
}

export function formatTc(digits: string, dropFrame: boolean): string {
  const p = digits.padStart(8, '0').slice(-8);
  return `${p.slice(0, 2)}:${p.slice(2, 4)}:${p.slice(4, 6)}${dropFrame ? ';' : ':'}${p.slice(6)}`;
}

export function formatUb(digits: string): string {
  return digits.replace(/(..)(?=.)/g, '$1 ');
}

/** Pasted or typed text -> digits, or null if it cannot be one. */
export function digitsFrom(text: string, length: number, hex: boolean): string | null {
  const clean = text.replace(/[\s:;.]/g, '').toUpperCase();
  const ok = hex ? /^[0-9A-F]+$/ : /^[0-9]+$/;
  return ok.test(clean) && clean.length <= length ? clean.padStart(length, '0') : null;
}
