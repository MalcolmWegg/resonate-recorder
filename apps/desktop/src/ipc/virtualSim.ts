import type { OutputMatrixStateDto, TrackMixSendDto } from '../stores/outputMatrixStore';
import type { MeterFrame, MeterTap, TrackInfo } from './types';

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

/** What the strip leaves of a track's level. */
function afterFader(peakDb: number, send: TrackMixSendDto | undefined): number {
  if (!send) return peakDb;
  return send.mute ? -60 : Math.max(-60, Math.min(0, peakDb + send.faderDb));
}

/** Loudest track on every output bus (order of the output matrix), as if panned centre. */
function virtualBuses(inputs: number[], matrix: OutputMatrixStateDto): number[] {
  const buses = Array.from({ length: 8 }, () => -96);
  if (!matrix.enabled) return buses;
  for (const send of matrix.trackSends) {
    const pre = inputs[send.index] ?? -60;
    const post = afterFader(pre, send);
    const ifb = send.ifbPre && !send.mute ? pre : post;
    if (send.sendMix) buses[2] = Math.max(buses[2], Math.min(0, post + matrix.masterMixDb));
    if (send.sendIfb1) buses[4] = Math.max(buses[4], ifb);
    if (send.sendIfb2) buses[5] = Math.max(buses[5], ifb);
  }
  buses[3] = buses[2];
  buses[0] = buses[2];
  buses[1] = buses[2];
  if (matrix.thumperOutEnabled) buses[6] = -9;
  if (matrix.ltcOutEnabled) buses[7] = -6;
  return buses;
}

export function stepVirtualMeters(
  tracks: TrackInfo[],
  toneActive: boolean,
  isRecording: boolean,
  matrix?: OutputMatrixStateDto,
  meterTap: MeterTap = 'PRE_FADER',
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
  const recorded: number[] = [];
  const inputPeaksDbfs = Array.from({ length: 64 }, () => -60);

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
    recorded.push(peak);
    if (t.inputSource >= 0 && t.inputSource < 64) inputPeaksDbfs[t.inputSource] = peak;
    if (peak > -0.5) {
      clipLatches[i] = true;
    }
    if (meterTap === 'POST_FADER' && !t.ltcChannel) {
      peak = afterFader(peak, matrix?.trackSends.find((s) => s.index === t.index));
    }
    const rms = Math.max(-60, peak - 5.5);
    if (peak >= holdPeaks[i] || holdAge[i] > 120) {
      holdPeaks[i] = peak;
      holdAge[i] = 0;
    } else {
      holdAge[i] += 1;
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
    inputPeaksDbfs,
    busPeaksDbfs: matrix ? virtualBuses(recorded, matrix) : undefined,
    duganGrDb,
    spectrumBins,
    dpcPeakUs: 128 + ((simTick * 13) % 130),
    dpcP99Us: 186 + ((simTick * 5) % 52),
    dpcSeverity: 'GREEN',
  };
}
