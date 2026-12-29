export interface ShowCueItem {
  id: string;
  title: string;
  /** Detected or tapped tempo; null when no clear beat was found and none was entered. */
  bpm: number | null;
  /** The timecode at the start of the song. */
  ltcOffset: string;
  /** Where beat 1 of a bar is. */
  beatOffsetSec?: number;
  /** When it is started and stopped by hand. */
  fadeInSec?: number;
  fadeOutSec?: number;
  durationSec: number;
  markers: { id: string; label: string; sec: number }[];
  /** Real waveform peaks (0..1) decoded from the cue file. */
  peaks: number[];
  /** The copy the recorder keeps of it (`songFiles.ts`). */
  file?: string;
}

export interface SamplePadItem {
  id: number;
  label: string;
  color: string;
  loop: boolean;
  active: boolean;
  /** The copy the recorder keeps of it (`songFiles.ts`). */
  file?: string;
}
