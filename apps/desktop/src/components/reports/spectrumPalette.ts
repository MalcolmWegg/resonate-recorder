/**
 * Spectroid-inspired log-frequency mapping, note lookup, and high-contrast
 * Inferno/Magma thermal colormap for real-time FFT & waterfall spectrogram.
 */

export const MIN_FREQ_HZ = 20;
export const MAX_FREQ_HZ = 20000;
export const LOG_MIN = Math.log10(MIN_FREQ_HZ);
export const LOG_MAX = Math.log10(MAX_FREQ_HZ);

export const FREQ_TICKS: ReadonlyArray<{ hz: number; label: string }> = [
  { hz: 20, label: '20' },
  { hz: 50, label: '50' },
  { hz: 100, label: '100' },
  { hz: 200, label: '200' },
  { hz: 500, label: '500' },
  { hz: 1000, label: '1k' },
  { hz: 2000, label: '2k' },
  { hz: 5000, label: '5k' },
  { hz: 10000, label: '10k' },
  { hz: 20000, label: '20k' },
];

export const DB_TICKS: readonly number[] = [0, -12, -24, -36, -48, -60, -72, -84, -96];

const NOTE_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];

/** Map a bin index (0..binCount-1) to its log-spaced center frequency in Hz. */
export function binIndexToHz(index: number, binCount: number): number {
  const t = binCount <= 1 ? 0 : index / (binCount - 1);
  return Math.pow(10, LOG_MIN + t * (LOG_MAX - LOG_MIN));
}

/** Map a frequency in Hz to normalized horizontal position [0..1]. */
export function hzToNormX(hz: number): number {
  const clamped = Math.max(MIN_FREQ_HZ, Math.min(MAX_FREQ_HZ, hz));
  return (Math.log10(clamped) - LOG_MIN) / (LOG_MAX - LOG_MIN);
}

/** Map normalized horizontal position [0..1] to frequency in Hz. */
export function normXToHz(t: number): number {
  const clamped = Math.max(0, Math.min(1, t));
  return Math.pow(10, LOG_MIN + clamped * (LOG_MAX - LOG_MIN));
}

/** Format frequency compactly for axis and HUD readouts. */
export function formatHz(hz: number): string {
  if (hz >= 1000) return `${(hz / 1000).toFixed(hz >= 10000 ? 1 : 2)} kHz`;
  return `${Math.round(hz)} Hz`;
}

/** Nearest equal-temperament musical note (A4 = 440 Hz) for pitch/hum spotting. */
export function hzToNote(hz: number): string {
  if (hz < 16 || hz > 20000) return '';
  const midi = Math.round(69 + 12 * Math.log2(hz / 440));
  const note = NOTE_NAMES[((midi % 12) + 12) % 12];
  const octave = Math.floor(midi / 12) - 1;
  return `${note}${octave}`;
}

/** High-contrast Spectroid-style thermal colormap stops: [t, r, g, b]. */
const STOPS: ReadonlyArray<readonly [number, number, number, number]> = [
  [0.0, 5, 6, 14],       // Noise floor: near-black midnight
  [0.16, 18, 12, 68],    // Deep indigo
  [0.34, 82, 18, 128],   // Violet / purple
  [0.52, 178, 34, 108],  // Magenta / crimson
  [0.7, 238, 92, 42],    // Fiery orange
  [0.86, 252, 198, 48],  // Bright amber-yellow
  [1.0, 255, 252, 232],  // Hot white peak
];

/** Pre-computed 256-entry RGB LUT for zero-alloc waterfall rendering at 60fps. */
export const SPECTROID_LUT: ReadonlyArray<readonly [number, number, number]> = Array.from(
  { length: 256 },
  (_, idx) => {
    const t = idx / 255;
    for (let s = 0; s < STOPS.length - 1; s += 1) {
      const [t0, r0, g0, b0] = STOPS[s];
      const [t1, r1, g1, b1] = STOPS[s + 1];
      if (t >= t0 && t <= t1) {
        const k = (t - t0) / (t1 - t0 || 1);
        return [
          Math.round(r0 + (r1 - r0) * k),
          Math.round(g0 + (g1 - g0) * k),
          Math.round(b0 + (b1 - b0) * k),
        ] as const;
      }
    }
    return [255, 252, 232] as const;
  },
);

export function dbToNorm(db: number, floorDb = -96): number {
  return Math.max(0, Math.min(1, (db - floorDb) / (0 - floorDb)));
}
