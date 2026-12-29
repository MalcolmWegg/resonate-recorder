import type { TcReadout } from './tcTypes';
import type { StatusBanner } from './types';

/** How late the audio driver calls. `NONE` = no interface is open, so there is nothing to measure. */
export type DpcSeverity = 'GREEN' | 'AMBER' | 'RED' | 'NONE';

/** One picture of every meter, sent about 60 times a second. */
export interface MeterFrame extends TcReadout {
  timecode: string;
  framesRecorded: number;
  /** Desktop backend only: sample rate of the take. The interface may not run at the project's. */
  recSampleRate?: number;
  peaksDbfs: number[];
  rmsDbfs: number[];
  peakHoldDbfs: number[];
  /** The recorded input clipped, wherever the meters are tapped. */
  clipped: boolean[];
  /** Desktop backend only: level on every hardware input of the interface, patched or not. */
  inputPeaksDbfs?: number[];
  /** Output buses in the order of the output matrix (-96 = silent or off). */
  busPeaksDbfs?: number[];
  duganGrDb: number[];
  /** Empty while no window has asked for it (`cmdWatchSpectrum`). */
  spectrumBins: number[];
  dpcPeakUs: number;
  dpcP99Us: number;
  dpcSeverity: DpcSeverity;
  /** Desktop backend only: active timecode source label (e.g. `LTC IN 16`, `TOD (system clock)`). */
  tcSource?: string;
  tcLocked?: boolean;
  /** Desktop backend only: backend-raised health banners. */
  banners?: StatusBanner[];
  /** Desktop backend only: changes when backend state changed outside a UI command. */
  stateRev?: number;
}
