import type { MeterFrame, TrackInfo } from './types';

export {
  createInitialSnapshot,
  generateLocalPreflight,
  generateLocalReportPreview,
} from './seedData';

let simPhase = 0;
let simTick = 120600;
const holdPeaks = Array.from({ length: 64 }, () => -60);
const holdAge = Array.from({ length: 64 }, () => 0);
const clipLatches = Array.from({ length: 64 }, () => false);

export function clearSimClips(channel?: number): void {
  if (typeof channel === 'number') {
    clipLatches[channel] = false;
    return;
  }
  clipLatches.fill(false);
}

export function stepVirtualMeters(
  tracks: TrackInfo[],
  toneActive: boolean,
  isRecording: boolean,
): MeterFrame {
  simPhase += 0.11;
  simTick += 1;
  const totalFrames = Math.floor(simTick / 2.5);
  const ff = totalFrames % 24;
  const totalSec = Math.floor(totalFrames / 24);
  const pad = (n: number) => String(n).padStart(2, '0');
  const timecode = `${pad(Math.floor(totalSec / 3600) % 24)}:${pad(Math.floor(totalSec / 60) % 60)}:${pad(totalSec % 60)}:${pad(ff)}`;

  const peaksDbfs: number[] = [];
  const rmsDbfs: number[] = [];
  const peakHoldDbfs: number[] = [];
  const clipped: boolean[] = [];
  const duganGrDb: number[] = [];

  for (let i = 0; i < tracks.length; i += 1) {
    const t = tracks[i];
    let peak = -60;
    if (toneActive && t.armed && !t.ltcChannel) {
      peak = -20.0;
    } else if (t.armed && !t.ltcChannel) {
      const w1 = Math.sin(simPhase * (0.9 + i * 0.19)) * 0.5 + 0.5;
      const w2 = Math.cos(simPhase * 0.31 + i * 1.1) * 0.5 + 0.5;
      const burst = i === 2 && simTick % 480 === 0 ? 0.96 : 0;
      const lin = Math.max(0.002, Math.min(0.98, 0.015 + w1 * w2 * 0.42 + burst));
      peak = Math.max(-60, Math.min(0, 20 * Math.log10(lin)));
    }
    const rms = Math.max(-60, peak - 5.5);
    if (peak >= holdPeaks[i] || holdAge[i] > 120) {
      holdPeaks[i] = peak;
      holdAge[i] = 0;
    } else {
      holdAge[i] += 1;
    }
    if (peak > -0.5) {
      clipLatches[i] = true;
    }
    peaksDbfs.push(peak);
    rmsDbfs.push(rms);
    peakHoldDbfs.push(holdPeaks[i]);
    clipped.push(clipLatches[i]);
    duganGrDb.push(
      t.duganMode === 'AUTO' && t.armed ? -Math.min(12, Math.max(0, (-peak - 14) * 0.35)) : 0,
    );
  }

  const spectrumBins = Array.from({ length: 64 }, (_, b) => {
    const norm = b / 64;
    const mod = Math.sin(simPhase * 1.2 + b * 0.28) * 0.5 + 0.5;
    const hum = b === 4 ? 14 : 0;
    return Math.max(-84, Math.min(-4, -70 + (1 - norm * 0.65) * 44 * mod + hum));
  });

  return {
    timecode,
    framesRecorded: isRecording ? simTick * 800 : 0,
    peaksDbfs,
    rmsDbfs,
    peakHoldDbfs,
    clipped,
    duganGrDb,
    spectrumBins,
    dpcPeakUs: 128 + ((simTick * 13) % 130),
    dpcP99Us: 186 + ((simTick * 5) % 52),
    dpcSeverity: 'GREEN',
  };
}
