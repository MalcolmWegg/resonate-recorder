import { SPECTROID_LUT } from './spectrumPalette';
import { AXIS_LEFT, AXIS_RIGHT } from './spectrumRenderer';
import type { WaterfallHistory } from './waterfallHistory';

/** What is on the canvas now, so that only new lines have to be drawn. */
export interface WaterfallView {
  line: number;
  spanSecs: number;
  width: number;
  height: number;
}

export function agoLabel(secs: number): string {
  if (secs === 0) return 'NOW';
  if (secs < 60) return `${Number(secs.toFixed(1))}s`;
  const rest = Math.round(secs % 60);
  return `${Math.floor(secs / 60)}:${String(rest).padStart(2, '0')}`;
}

/** Newest at the top, `spanSecs` ago at the bottom. Returns what is on the canvas afterwards. */
export function drawWaterfallPane(
  c: HTMLCanvasElement,
  dpr: number,
  history: WaterfallHistory,
  nowMs: number,
  spanSecs: number,
  shown: WaterfallView | null,
): WaterfallView | null {
  const ctx = c.getContext('2d');
  if (!ctx || typeof ctx.save !== 'function' || typeof ctx.createImageData !== 'function') return null;
  const n = history.bins;
  if (n < 2 || c.height < 1) return null;

  const lineMs = (spanSecs * 1000) / c.height;
  // Only lines whose time is over are drawn, so a line never changes afterwards.
  const line = Math.floor(nowMs / lineMs) - 1;
  const fits =
    shown !== null &&
    shown.spanSecs === spanSecs &&
    shown.width === c.width &&
    shown.height === c.height &&
    line >= shown.line;
  const fresh = fits ? Math.min(c.height, line - shown.line) : c.height;
  if (fresh === 0) return shown;

  const plotX = Math.round(AXIS_LEFT * dpr);
  const plotW = Math.max(10, c.width - Math.round((AXIS_LEFT + AXIS_RIGHT) * dpr));
  const kept = c.height - fresh;
  if (kept > 0) ctx.drawImage(c, plotX, 0, plotW, kept, plotX, fresh, plotW, kept);

  const img = ctx.createImageData(plotW, fresh);
  const data = img.data;
  const levels = new Uint8Array(n);
  for (let y = 0; y < fresh; y += 1) {
    const from = (line - y) * lineMs;
    if (!history.loudest(from, from + lineMs, levels)) levels.fill(0);
    for (let px = 0; px < plotW; px += 1) {
      const fBin = (px / Math.max(1, plotW - 1)) * (n - 1);
      const i0 = Math.floor(fBin);
      const i1 = Math.min(n - 1, i0 + 1);
      const [r, g, b] = SPECTROID_LUT[Math.round(levels[i0] + (levels[i1] - levels[i0]) * (fBin - i0))];
      const off = (y * plotW + px) * 4;
      data[off] = r;
      data[off + 1] = g;
      data[off + 2] = b;
      data[off + 3] = 255;
    }
  }
  ctx.putImageData(img, plotX, 0);
  if (!fits) drawTimeAxis(ctx, c, dpr, spanSecs);
  return { line, spanSecs, width: c.width, height: c.height };
}

function drawTimeAxis(ctx: CanvasRenderingContext2D, c: HTMLCanvasElement, dpr: number, spanSecs: number): void {
  ctx.save();
  ctx.scale(dpr, dpr);
  const h = c.height / dpr;
  ctx.fillStyle = '#05060E';
  ctx.fillRect(0, 0, AXIS_LEFT, h);
  ctx.fillStyle = '#94A3B8';
  ctx.strokeStyle = '#64748B';
  ctx.font = '10px ui-monospace, SFMono-Regular, Menlo, monospace';
  ctx.textAlign = 'right';
  const parts = h >= 160 ? 4 : 2;
  for (let i = 0; i <= parts; i += 1) {
    const y = (i / parts) * h;
    ctx.textBaseline = i === 0 ? 'top' : i === parts ? 'bottom' : 'middle';
    ctx.fillText(agoLabel((i / parts) * spanSecs), AXIS_LEFT - 7, y);
    ctx.beginPath();
    ctx.moveTo(AXIS_LEFT - 4, Math.min(h - 0.5, y + 0.5));
    ctx.lineTo(AXIS_LEFT, Math.min(h - 0.5, y + 0.5));
    ctx.stroke();
  }
  ctx.restore();
}
