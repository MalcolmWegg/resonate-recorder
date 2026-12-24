import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { PowerPill } from '../components/top-bar/PowerPill';
import { useDiagnosticsStore } from '../stores/diagnosticsStore';

function show(power: { onBattery: boolean; percent: number | null; minutesLeft: number | null } | null) {
  useDiagnosticsStore.getState().setPower(power);
  const { unmount } = render(<PowerPill />);
  const pill = screen.queryByTestId('power-pill');
  const seen = pill && { text: pill.textContent, title: pill.title, red: pill.className.includes('text-status-rec') };
  unmount();
  return seen;
}

describe('battery in the title bar', () => {
  it('shows what the computer reports, and nothing without a battery', () => {
    expect(show(null)).toBeNull();
    expect(show({ onBattery: false, percent: 97, minutesLeft: null })).toEqual({
      text: 'AC97%',
      title: 'Power supply connected, battery 97%',
      red: false,
    });
    expect(show({ onBattery: true, percent: 64, minutesLeft: 125 })).toEqual({
      text: 'BATT64%',
      title: 'Running on the battery: 64% left, about 2h05m',
      red: false,
    });
    expect(show({ onBattery: true, percent: 25, minutesLeft: null })?.red).toBe(true);
    expect(show({ onBattery: true, percent: null, minutesLeft: null })?.text).toBe('BATT--');
  });
});
