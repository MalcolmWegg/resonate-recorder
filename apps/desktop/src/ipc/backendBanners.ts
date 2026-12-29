/** Which alerts belong to the recorder, and how its current set replaces them on the screen. */
import type { StatusBanner } from './types';
import { useTransportStore } from '../stores/transportStore';

/** Banner codes raised/cleared by the backend health monitor. */
export const BACKEND_BANNER_CODES = [
  'AUDIO_DEVICE',
  'AUDIO_RATE',
  'AUDIO_RESTART',
  'DROPOUT',
  'REC_FAIL',
  'BACKUP_FAIL',
  'UNPATCHED',
  'REMOTE',
  'ALWAYS_RECORD',
  'COMPANION',
  'NO_INPUT',
  'PREROLL_SHORT',
  'MIRROR_VERIFY',
  'LTC_LOST',
  'TC_DRIFT',
  'FPS_MISMATCH',
  'AUDIO_OPEN',
  'TAKE_RECOVERED',
  'REC_FOLDER',
  'TAKE_LIST',
  'DRIVE_GONE',
  'DRIVE_SPACE',
  'DRIVE_SWAPPED',
  'DRIVE_SLOW',
  'POWER',
  'POWER_CLOSED',
  'TAKE_LOG',
  'CARD_1',
  'CARD_2',
  'THIRD_DRIVE',
  'CATCH_UP',
  'ROLL_LISTS',
  'AUTO_ROLL',
  'WINDOW_BACK',
  'ONE_PROGRAM',
  'RECORDER_BACK',
  'FAILED_INSIDE',
  'SIDE_FAULT',
  'LTC_OUT',
  'HW_OUT',
  'TONE',
  'SETTINGS',
  'RADIO',
  'DEAD_LINE',
  'SETTINGS_SAVE',
] as const;

/** Replace backend-owned banners with the backend's current set. */
export function applyBackendBanners(banners: StatusBanner[]): void {
  const transport = useTransportStore.getState();
  const owned = new Set<string>(BACKEND_BANNER_CODES);
  const incoming = new Set(banners.map((b) => b.code));
  for (const b of transport.banners) {
    if (owned.has(b.code) && !incoming.has(b.code)) transport.dismissBanner(b.code);
  }
  transport.forgetHidden(incoming);
  for (const b of banners) {
    if (transport.hidden[b.code] === b.message) continue;
    const cur = useTransportStore.getState().banners.find((x) => x.code === b.code);
    if (!cur || cur.message !== b.message || cur.severity !== b.severity) transport.pushBanner(b);
  }
}
