import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { PreflightPanel } from '../components/reports/PreflightPanel';
import { SpectrumCanvas } from '../components/reports/SpectrumCanvas';
import { loadSpan, saveSpan, WaterfallHistory } from '../components/reports/waterfallHistory';
import { agoLabel, drawWaterfallPane } from '../components/reports/waterfallRenderer';

const bins = (db: number) => new Float32Array(4).fill(db);

/** Keeps what is drawn, line by line (one value a line is enough). */
function fakeCanvas(height: number) {
  const lines: number[] = new Array(height).fill(-1);
  const drawn: number[] = [];
  const nop = () => undefined;
  const ctx = {
    save: nop, restore: nop, scale: nop, fillRect: nop, fillText: nop, beginPath: nop, moveTo: nop, lineTo: nop, stroke: nop,
    createImageData: (w: number, h: number) => ({ width: w, height: h, data: new Uint8ClampedArray(w * h * 4) }),
    drawImage: (_c: unknown, _x: number, _y: number, _w: number, kept: number, _dx: number, to: number) => {
      const old = lines.slice(0, kept);
      old.forEach((v, i) => (lines[to + i] = v));
    },
    putImageData: (img: { width: number; height: number; data: Uint8ClampedArray }) => {
      drawn.push(img.height);
      for (let y = 0; y < img.height; y += 1) {
        const o = y * img.width * 4;
        lines[y] = img.data[o] + img.data[o + 1] + img.data[o + 2];
      }
    },
  };
  return { canvas: { width: 100, height, getContext: () => ctx } as unknown as HTMLCanvasElement, lines, drawn };
}

describe('waterfall time', () => {
  afterEach(() => window.localStorage.clear());

  it('keeps a short loud sound at the slowest setting', () => {
    const h = new WaterfallHistory(4);
    for (let t = 0; t < 10_000; t += 20) h.push(t, bins(t === 4_000 ? -6 : -90));
    const out = new Uint8Array(4);
    expect(h.loudest(3_000, 5_000, out)).toBe(true);
    expect(out[0]).toBeGreaterThan(200);
    expect(h.loudest(5_000, 7_000, out)).toBe(true);
    expect(out[0]).toBeLessThan(40);
    expect(h.loudest(20_000, 21_000, out)).toBe(false);
  });

  it('forgets the oldest and keeps the newest when it is full', () => {
    const h = new WaterfallHistory(4, 100);
    for (let i = 0; i < 250; i += 1) h.push(i * 20, bins(-12));
    const out = new Uint8Array(4);
    expect(h.loudest(0, 2_900, out)).toBe(false);
    expect(h.loudest(4_900, 5_000, out)).toBe(true);
  });

  it('puts a sound where the time axis says, also after changing the time', () => {
    const h = new WaterfallHistory(4);
    for (let t = 0; t <= 60_000; t += 20) h.push(t, bins(t >= 50_000 && t < 51_000 ? 0 : -96));
    const { canvas, lines, drawn } = fakeCanvas(300);
    const loudAt = () => {
      const top = Math.max(...lines);
      return lines.findIndex((v) => v === top) / 300;
    };
    let view = drawWaterfallPane(canvas, 1, h, 60_000, 15, null);
    expect(loudAt() * 15).toBeCloseTo(9, 0);
    view = drawWaterfallPane(canvas, 1, h, 60_000, 60, view);
    expect(loudAt() * 60).toBeCloseTo(9, 0);
    // From now on only the new lines are drawn, and the old ones move down.
    view = drawWaterfallPane(canvas, 1, h, 60_400, 60, view);
    expect(drawn).toEqual([300, 300, 2]);
    drawWaterfallPane(canvas, 1, h, 60_400, 60, view);
    expect(drawn).toHaveLength(3);
  });

  it('labels the axis and remembers the choice', () => {
    expect([0, 3.75, 15, 75, 600].map(agoLabel)).toEqual(['NOW', '3.8s', '15s', '1:15', '10:00']);
    expect(loadSpan()).toBe(15);
    render(<SpectrumCanvas />);
    fireEvent.click(screen.getByRole('button', { name: '5M' }));
    expect(screen.getByRole('button', { name: '5M' })).toHaveAttribute('aria-pressed', 'true');
    expect(loadSpan()).toBe(300);
    saveSpan(7);
    expect(loadSpan()).toBe(15);
    fireEvent.click(screen.getByRole('button', { name: 'fft' }));
    expect(screen.queryByRole('group', { name: 'Waterfall time' })).toBeNull();
  });
});

it('opens the pre-flight results after a run and folds them away again', async () => {
  vi.useRealTimers();
  render(<PreflightPanel />);
  await act(async () => fireEvent.click(screen.getByRole('button', { name: 'RUN PRE-FLIGHT AUDIT' })));
  fireEvent.click(await screen.findByRole('button', { name: 'HIDE RESULTS' }));
  expect(screen.getByRole('button', { name: 'SHOW RESULTS' })).toHaveAttribute('aria-expanded', 'false');
});
