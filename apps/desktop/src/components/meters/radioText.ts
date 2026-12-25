import type { RadioChannel } from '../../ipc/bridges';

type Battery = Pick<RadioChannel, 'batteryPercent' | 'batteryBars' | 'batteryMinutes'>;

export const hours = (minutes: number) => `${Math.floor(minutes / 60)}:${String(minutes % 60).padStart(2, '0')}`;

/** What the receiver tells of the battery, best first. `null` = nothing. */
export function batteryText(c: Battery): string | null {
  if (c.batteryPercent !== null) return `${c.batteryPercent}%`;
  if (c.batteryBars !== null) return `${c.batteryBars}/5`;
  if (c.batteryMinutes !== null) return hours(c.batteryMinutes);
  return null;
}

/** 0 to 4 bars: -95 dBm and below is no signal, -55 dBm and above is full. */
export function signalBars(dbm: number | null): number {
  if (dbm === null || dbm <= -95) return 0;
  return Math.min(4, 1 + Math.floor((dbm + 95) / 13));
}
