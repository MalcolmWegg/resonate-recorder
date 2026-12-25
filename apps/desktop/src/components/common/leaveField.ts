import type { KeyboardEvent } from 'react';

/**
 * Enter and Esc finish typing. As long as a field has the cursor, Space types a blank and does
 * not record.
 */
export function leaveOnEnter(e: KeyboardEvent<HTMLInputElement>): void {
  // Enter that ends a composed character (IME) belongs to the character.
  if (e.nativeEvent.isComposing) return;
  if (e.key === 'Enter' || e.key === 'Escape') {
    e.preventDefault();
    e.currentTarget.blur();
  }
}
