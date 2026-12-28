import type { MeterFrame } from './types';
import { noteWindowError } from './windowErrors';

type MeterListener = (frame: MeterFrame) => void;

const EMPTY_FRAME: MeterFrame = {
  timecode: '00:00:00:00',
  framesRecorded: 0,
  peaksDbfs: Array.from({ length: 16 }, () => -60),
  rmsDbfs: Array.from({ length: 16 }, () => -64),
  peakHoldDbfs: Array.from({ length: 16 }, () => -60),
  clipped: Array.from({ length: 16 }, () => false),
  inputPeaksDbfs: [],
  busPeaksDbfs: Array.from({ length: 8 }, () => -96),
  duganGrDb: Array.from({ length: 16 }, () => 0),
  spectrumBins: Array.from({ length: 64 }, () => -72),
  dpcPeakUs: 0,
  dpcP99Us: 0,
  dpcSeverity: 'NONE',
};

let latestFrame: MeterFrame = EMPTY_FRAME;
const listeners = new Set<MeterListener>();

/** Publish a 60fps meter frame without triggering React state updates. */
export function publishMeterFrame(frame: MeterFrame): void {
  latestFrame = frame;
  for (const listener of listeners) {
    try {
      listener(frame);
    } catch (err) {
      // One broken reader must not keep the frame from the others, the timecode for one.
      noteWindowError('reading the meters', err);
    }
  }
}

export function getLatestMeterFrame(): MeterFrame {
  return latestFrame;
}

export function subscribeMeterFrames(listener: MeterListener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Q13: Expanded upper-range broadcast scale (-60..0 dBFS; -24..0 spans ~60% width). */
export function broadcastScaleNorm(dbfs: number): number {
  const clamped = Math.max(-60, Math.min(0, dbfs));
  if (clamped >= -24) {
    return 0.4 + ((clamped + 24) / 24) * 0.6;
  }
  return ((clamped + 60) / 36) * 0.4;
}
