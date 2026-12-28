import { DB_TICKS, dbToNorm, FREQ_TICKS, hzToNormX } from './spectrumPalette';

export const AXIS_LEFT = 42;
export const AXIS_RIGHT = 10;
export const AXIS_TOP = 10;
export const AXIS_BOTTOM = 22;
export const FLOOR_DB = -96;

/** Equal texts look the same: the curves to an eighth of a pixel, and all that is around them. */
export function fftPicture(
  c: HTMLCanvasElement,
  dpr: number,
  smooth: Float32Array,
  peaks: Float32Array,
  peakHoldOn: boolean,
  hoverNormX: number | null,
): string {
  const fine = c.height * 8;
  const ys = (arr: Float32Array) => Array.from(arr, (db) => Math.round(dbToNorm(db, FLOOR_DB) * fine)).join();
  return `${c.width} ${c.height} ${dpr} ${hoverNormX} ${ys(smooth)} ${peakHoldOn ? ys(peaks) : '-'}`;
}

export function drawFftPane(
  c: HTMLCanvasElement,
  dpr: number,
  smooth: Float32Array,
  peaks: Float32Array,
  peakHoldOn: boolean,
  hoverNormX: number | null,
): void {
  const ctx = c.getContext('2d');
  if (!ctx || typeof ctx.save !== 'function' || typeof ctx.createImageData !== 'function') return;
  const n = smooth.length;
  if (n < 2) return;

  ctx.save();
  ctx.scale(dpr, dpr);
  const w = c.width / dpr;
  const h = c.height / dpr;
  const plotW = Math.max(10, w - AXIS_LEFT - AXIS_RIGHT);
  const plotH = Math.max(10, h - AXIS_TOP - AXIS_BOTTOM);

  ctx.fillStyle = '#07080D';
  ctx.fillRect(0, 0, w, h);

  // Horizontal dBFS gridlines
  ctx.font = '10px ui-monospace, SFMono-Regular, Menlo, monospace';
  ctx.textAlign = 'right';
  ctx.textBaseline = 'middle';
  for (const db of DB_TICKS) {
    const y = AXIS_TOP + (1 - dbToNorm(db, FLOOR_DB)) * plotH;
    ctx.strokeStyle = db === -24 ? 'rgba(0, 229, 255, 0.28)' : 'rgba(255, 255, 255, 0.07)';
    ctx.lineWidth = db === -24 ? 1 : 0.75;
    ctx.beginPath();
    ctx.moveTo(AXIS_LEFT, y);
    ctx.lineTo(AXIS_LEFT + plotW, y);
    ctx.stroke();
    if (db % 24 === 0 || db === -12) {
      ctx.fillStyle = db === -24 ? '#00E5FF' : '#64748B';
      ctx.fillText(`${db}`, AXIS_LEFT - 5, y);
    }
  }

  // Vertical log-frequency gridlines
  ctx.textAlign = 'center';
  ctx.textBaseline = 'top';
  for (const tick of FREQ_TICKS) {
    const x = AXIS_LEFT + hzToNormX(tick.hz) * plotW;
    ctx.strokeStyle = 'rgba(255, 255, 255, 0.08)';
    ctx.lineWidth = 0.75;
    ctx.beginPath();
    ctx.moveTo(x, AXIS_TOP);
    ctx.lineTo(x, AXIS_TOP + plotH);
    ctx.stroke();
    ctx.fillStyle = '#94A3B8';
    ctx.fillText(tick.label, x, AXIS_TOP + plotH + 5);
  }

  const traceCurve = (arr: Float32Array) => {
    ctx.beginPath();
    for (let i = 0; i < n; i += 1) {
      const x = AXIS_LEFT + (i / (n - 1)) * plotW;
      const y = AXIS_TOP + (1 - dbToNorm(arr[i], FLOOR_DB)) * plotH;
      if (i === 0) ctx.moveTo(x, y);
      else {
        const px = AXIS_LEFT + ((i - 1) / (n - 1)) * plotW;
        const py = AXIS_TOP + (1 - dbToNorm(arr[i - 1], FLOOR_DB)) * plotH;
        ctx.quadraticCurveTo(px, py, (px + x) * 0.5, (py + y) * 0.5);
      }
    }
    ctx.lineTo(AXIS_LEFT + plotW, AXIS_TOP + (1 - dbToNorm(arr[n - 1], FLOOR_DB)) * plotH);
  };

  // Translucent thermal fill under live curve
  traceCurve(smooth);
  ctx.lineTo(AXIS_LEFT + plotW, AXIS_TOP + plotH);
  ctx.lineTo(AXIS_LEFT, AXIS_TOP + plotH);
  ctx.closePath();
  const grad = ctx.createLinearGradient(0, AXIS_TOP, 0, AXIS_TOP + plotH);
  grad.addColorStop(0.0, 'rgba(255, 92, 64, 0.55)');
  grad.addColorStop(0.35, 'rgba(255, 196, 46, 0.35)');
  grad.addColorStop(0.7, 'rgba(0, 229, 255, 0.22)');
  grad.addColorStop(1.0, 'rgba(20, 14, 68, 0.08)');
  ctx.fillStyle = grad;
  ctx.fill();

  // Live FFT stroke
  traceCurve(smooth);
  ctx.strokeStyle = '#38BDF8';
  ctx.lineWidth = 1.6;
  ctx.stroke();

  // Golden Peak-Hold trace
  if (peakHoldOn) {
    traceCurve(peaks);
    ctx.strokeStyle = 'rgba(250, 204, 21, 0.85)';
    ctx.lineWidth = 1.1;
    ctx.stroke();
  }

  // Hover crosshair
  if (hoverNormX !== null) {
    const hx = AXIS_LEFT + hoverNormX * plotW;
    ctx.strokeStyle = 'rgba(255, 255, 255, 0.45)';
    ctx.setLineDash([3, 3]);
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(hx, AXIS_TOP);
    ctx.lineTo(hx, AXIS_TOP + plotH);
    ctx.stroke();
    ctx.setLineDash([]);
  }

  ctx.restore();
}
