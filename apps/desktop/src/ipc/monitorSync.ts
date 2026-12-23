/**
 * Headphone controls (source, DIM, level, limiter) and the meter tap (Q50) between the monitor store and the recorder.
 * Solo / PFL / gain / low cut / phase live on the tracks and travel with them.
 */
import { useLayoutStore } from '../stores/layoutStore';
import { useMonitorStore } from '../stores/monitorStore';
import { cmdSetMeterBallistics, cmdSetMonitorState } from './commands';
import type { MonitorState } from './types';

type PhonesFields = Pick<
  MonitorState,
  'source' | 'dim' | 'levelPct' | 'mixLimiterEnabled' | 'meterTap'
>;

let last: PhonesFields | null = null;

function pick(m: PhonesFields): PhonesFields {
  const { source, dim, levelPct, mixLimiterEnabled, meterTap } = m;
  return { source, dim, levelPct, mixLimiterEnabled, meterTap };
}

/** Show what the recorder really does (after a start or a reload). */
export function applyMonitorSnapshot(monitor: MonitorState): void {
  last = pick(monitor);
  useMonitorStore.setState(last);
}

/** Send whatever the operator changed; rejects with the recorder's reason. */
export async function pushMonitor(): Promise<void> {
  const cur = pick(useMonitorStore.getState());
  const prev = last;
  if (!prev) return;
  const diff = Object.fromEntries(
    Object.entries(cur).filter(([k, v]) => prev[k as keyof PhonesFields] !== v),
  );
  if (Object.keys(diff).length === 0) return;
  last = cur;
  await cmdSetMonitorState(diff);
}

/** The meter fall-off and peak hold are remembered on this screen, so hand them over at launch. */
export function sendMeterBallistics(): void {
  const { meterDecayDbPerSec, meterPeakHoldSecs } = useLayoutStore.getState();
  void cmdSetMeterBallistics(meterDecayDbPerSec, meterPeakHoldSecs).catch(() => null);
}
