import { describe, expect, it } from 'vitest';
import { drawMeter, meterPicture, samePicture, type MeterValues } from '../components/meters/meterPicture';
import { broadcastScaleNorm } from '../ipc/meterBus';

/** Just enough of a canvas to see what is on it: whole pixels, colours laid over each other. */
function sheet(w: number, h: number) {
  const px = new Array<string>(w * h).fill('empty');
  const ctx = {
    fillStyle: '',
    fillRect(x: number, y: number, rw: number, rh: number) {
      const solid = /^#[0-9A-F]{6}$/i.test(ctx.fillStyle);
      for (let j = Math.max(0, y); j < Math.min(h, y + rh); j += 1)
        for (let i = Math.max(0, x); i < Math.min(w, x + rw); i += 1) px[j * w + i] = solid ? ctx.fillStyle : `${px[j * w + i]}+${ctx.fillStyle}`;
    },
  };
  return { ctx: ctx as unknown as CanvasRenderingContext2D, look: () => px.join('|') };
}

/** The meter as it was drawn up to 0.2.0-dev.23, on every frame. The look must not change. */
function before(ctx: CanvasRenderingContext2D, v: MeterValues, w: number, h: number, lying: boolean, now: number) {
  const [peakN, rmsN, holdN] = [v.peak, v.rms, v.hold].map(broadcastScaleNorm);
  const [warnStart, hotStart] = [broadcastScaleNorm(-12), broadcastScaleNorm(-3)];
  const box = (color: string, x: number, y: number, bw: number, bh: number) => {
    ctx.fillStyle = color;
    ctx.fillRect(x, y, bw, bh);
  };
  const lamp = v.clip ? (Math.floor(now / 500) % 2 === 0 ? '#FF2A2A' : '#7A1515') : '#222832';
  box('#111419', 0, 0, w, h);
  if (lying) {
    const barW = Math.max(16, w - 15);
    const barH = Math.max(6, h - 6);
    box('#11151B', 0, 3, barW, barH);
    const seg = (from: number, to: number, color: string) => {
      const [x0, x1] = [Math.round(from * barW), Math.round(to * barW)];
      if (to > from && x1 > x0) box(`${color}${v.armed ? '' : '55'}`, x0, 3, x1 - x0, barH);
    };
    seg(0, Math.min(peakN, warnStart), '#00C853');
    seg(warnStart, Math.min(peakN, hotStart), '#FFB000');
    seg(hotStart, peakN, '#FF2A2A');
    if (v.showRms && rmsN > 0.01) box(v.armed ? 'rgba(0, 229, 255, 0.85)' : 'rgba(0, 229, 255, 0.35)', 0, Math.floor(h / 2) - 1, Math.round(rmsN * barW), 2);
    for (const db of [-48, -36, -24, -20, -12, -6, -3])
      box(db === -20 ? 'rgba(255,255,255,0.55)' : 'rgba(255,255,255,0.14)', Math.round(broadcastScaleNorm(db) * barW), 0, 1, h);
    if (holdN > 0.01) box('#FFFFFF', Math.min(barW - 2, Math.max(0, Math.round(holdN * barW))), 1, 2, h - 2);
    box(lamp, w - 12, 2, 11, h - 4);
  } else {
    const barH = Math.max(10, h - 13);
    const yOf = (norm: number) => 12 + (1 - norm) * barH;
    const seg = (from: number, to: number, color: string) => {
      const [top, bottom] = [Math.round(yOf(to)), Math.round(yOf(from))];
      if (to > from) box(color, 3, top, w - 6, Math.max(1, bottom - top));
    };
    seg(0, Math.min(peakN, warnStart), '#00C853');
    seg(warnStart, Math.min(peakN, hotStart), '#FFB000');
    seg(hotStart, peakN, '#FF2A2A');
    if (holdN > 0.01) box('#FFFFFF', 2, Math.round(yOf(holdN)), w - 4, 2);
    box(lamp, 2, 1, w - 4, 9);
  }
}

describe('what is seen of a meter', () => {
  const some = [-200, -60, -59.9, -59.5, -48, -24, -20, -12.05, -12, -11.95, -6, -3.02, -3, -2.98, -0.5, 0, 3];
  let seed = 5;
  const random = () => (seed = (seed * 48271) % 2147483647) / 2147483647;
  const level = () => (random() < 0.4 ? some[Math.floor(random() * some.length)] : -65 + random() * 67);
  const values = (): MeterValues => ({
    peak: level(),
    rms: level(),
    hold: level(),
    clip: random() < 0.3,
    armed: random() < 0.7,
    showRms: random() < 0.5,
  });

  it.each([
    [320, 18, true],
    [97, 18, true],
    [24, 160, false],
  ])('is the same as before, %i x %i', (w, h, lying) => {
    for (let n = 0; n < 1500; n += 1) {
      const [v, now] = [values(), random() * 5000];
      const [was, is] = [sheet(w, h), sheet(w, h)];
      before(was.ctx, v, w, h, lying, now);
      drawMeter(is.ctx, meterPicture(v, w, h, lying, now), 1);
      expect(is.look() === was.look(), JSON.stringify({ v, now })).toBe(true);
    }
  });

  it('two equal pictures look the same, and a difference that can be seen makes another picture', () => {
    let equal = 0;
    for (let n = 0; n < 1500; n += 1) {
      const a = values();
      const b = { ...a, peak: a.peak + (random() - 0.5) * 0.3, hold: a.hold + (random() - 0.5) * 0.3 };
      const [pa, pb] = [meterPicture(a, 320, 18, true, 0), meterPicture(b, 320, 18, true, 100)];
      const [sa, sb] = [sheet(320, 18), sheet(320, 18)];
      before(sa.ctx, a, 320, 18, true, 0);
      before(sb.ctx, b, 320, 18, true, 100);
      if (samePicture(pa, pb)) {
        equal += 1;
        expect(sa.look() === sb.look()).toBe(true);
      }
    }
    expect(equal).toBeGreaterThan(100);
  });
});
