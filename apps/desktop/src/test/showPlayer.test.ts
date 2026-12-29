import { describe, expect, it } from 'vitest';
import { measureBeat } from '../ipc/tempo';

const SR = 48000;

function sine(sec: number, hz: number): Float32Array {
  const out = new Float32Array(SR * sec);
  for (let i = 0; i < out.length; i += 1) out[i] = 0.5 * Math.sin((2 * Math.PI * hz * i) / SR);
  return out;
}

/** The first of every four is louder. */
function clicks(sec: number, bpm: number, from = 0): Float32Array {
  const out = new Float32Array(SR * sec);
  for (let n = 0; ; n += 1) {
    const start = Math.round((from + (n * 60) / bpm) * SR);
    if (start >= out.length) break;
    const top = n % 4 === 0 ? 0.8 : 0.4;
    for (let i = 0; i < 960 && start + i < out.length; i += 1) out[start + i] = top * Math.exp(-i / 200);
  }
  return out;
}

describe('show player tempo detection', () => {
  it('reports no tempo for a steady tone (no invented BPM)', () => {
    expect(measureBeat(sine(10, 1000), SR)).toBeNull();
  });

  it('reports no tempo for silence', () => {
    expect(measureBeat(new Float32Array(SR * 5), SR)).toBeNull();
  });

  it('measures a 120 BPM click track', () => {
    expect(measureBeat(clicks(12, 120), SR)?.bpm).toBe(120);
  });

  it('is exact enough for a grid over a whole song, and finds beat 1', () => {
    for (const [bpm, from] of [[127.63, 0.35], [93, 1.2], [174.2, 0.01], [68.5, 2.1]]) {
      const beat = measureBeat(clicks(60, bpm, from), SR);
      // In four minutes the grid is off by less than a twentieth of a second.
      expect(Math.abs((beat?.bpm ?? 0) / bpm - 1) * 240, String(bpm)).toBeLessThan(0.05);
      expect(Math.abs((beat?.offsetSec ?? 9) - from), String(bpm)).toBeLessThan(0.02);
    }
  });
});
