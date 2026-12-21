import { describe, expect, it } from 'vitest';
import { estimateTempo } from '../ipc/showPlayer';

const SR = 48000;

function sine(sec: number, hz: number): Float32Array {
  const out = new Float32Array(SR * sec);
  for (let i = 0; i < out.length; i += 1) out[i] = 0.5 * Math.sin((2 * Math.PI * hz * i) / SR);
  return out;
}

function clicks(sec: number, bpm: number): Float32Array {
  const out = new Float32Array(SR * sec);
  const every = Math.round((SR * 60) / bpm);
  for (let start = 0; start < out.length; start += every) {
    for (let i = 0; i < 960 && start + i < out.length; i += 1) out[start + i] = 0.8 * Math.exp(-i / 200);
  }
  return out;
}

describe('show player tempo detection', () => {
  it('reports no tempo for a steady tone (no invented BPM)', () => {
    expect(estimateTempo(sine(10, 1000), SR)).toBeNull();
  });

  it('reports no tempo for silence', () => {
    expect(estimateTempo(new Float32Array(SR * 5), SR)).toBeNull();
  });

  it('measures a 120 BPM click track', () => {
    const bpm = estimateTempo(clicks(12, 120), SR);
    expect(bpm).not.toBeNull();
    expect(Math.abs((bpm ?? 0) - 120)).toBeLessThanOrEqual(2);
  });
});
