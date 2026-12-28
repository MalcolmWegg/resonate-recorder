import { broadcastScaleNorm } from '../../ipc/meterBus';

/** What a meter is told. */
export interface MeterValues {
  peak: number;
  rms: number;
  hold: number;
  clip: boolean;
  armed: boolean;
  /** Only the lying meter has it. */
  showRms: boolean;
}

/** Colour, x, y, width, height. */
type Box = readonly [string, number, number, number, number];

const TICKS_DBFS = [-48, -36, -24, -20, -12, -6, -3];
const WARN = broadcastScaleNorm(-12);
const HOT = broadcastScaleNorm(-3);
const BLINK_MS = 500;

/**
 * Everything that is seen of a meter, in whole pixels, and nothing else: two equal pictures look
 * the same. The meter draws from this alone.
 */
export interface MeterPicture {
  w: number;
  h: number;
  lying: boolean;
  armed: boolean;
  /** Where the bar ends. */
  bar: number;
  /** 0 = silent, 1 = green, 2 = up to yellow, 3 = up to red. */
  colours: number;
  /** -1 = not shown. */
  rms: number;
  hold: number;
  lamp: string;
}

const lyingWidth = (w: number) => Math.max(16, w - 15);
const standingY = (h: number, norm: number) => Math.round(12 + (1 - norm) * Math.max(10, h - 13));

export function meterPicture(v: MeterValues, w: number, h: number, lying: boolean, nowMs: number): MeterPicture {
  const peak = broadcastScaleNorm(v.peak);
  const rms = broadcastScaleNorm(v.rms);
  const hold = broadcastScaleNorm(v.hold);
  const at = (norm: number) => (lying ? Math.round(norm * lyingWidth(w)) : standingY(h, norm));
  // Blinking red clip latch (> -0.5 dBFS)
  const blinkOn = Math.floor(nowMs / BLINK_MS) % 2 === 0;
  return {
    w,
    h,
    lying,
    armed: v.armed || !lying,
    bar: at(peak),
    colours: peak > HOT ? 3 : peak > WARN ? 2 : peak > 0 ? 1 : 0,
    rms: lying && v.showRms && rms > 0.01 ? at(rms) : -1,
    hold: hold > 0.01 ? at(hold) : -1,
    lamp: !v.clip ? '#222832' : blinkOn ? '#FF2A2A' : '#7A1515',
  };
}

export function samePicture(a: MeterPicture | null, b: MeterPicture): boolean {
  return (
    a !== null &&
    a.bar === b.bar &&
    a.hold === b.hold &&
    a.rms === b.rms &&
    a.colours === b.colours &&
    a.lamp === b.lamp &&
    a.armed === b.armed &&
    a.lying === b.lying &&
    a.w === b.w &&
    a.h === b.h
  );
}

function lyingBoxes(p: MeterPicture): Box[] {
  const { w, h, bar, armed } = p;
  const barW = lyingWidth(w);
  const barY = 3;
  const barH = Math.max(6, h - 6);
  const alpha = armed ? '' : '55';
  const [warn, hot] = [Math.round(WARN * barW), Math.round(HOT * barW)];
  const part = (from: number, to: number, color: string): Box => [`${color}${alpha}`, from, barY, to - from, barH];
  const boxes: Box[] = [
    // Subtle trough background
    ['#11151B', 0, barY, barW, barH],
    part(0, Math.min(bar, warn), '#00C853'),
    part(warn, Math.min(bar, hot), '#FFB000'),
    part(hot, bar, '#FF2A2A'),
  ];
  // Optional RMS indicator line (off by default for clean broadcast bars)
  if (p.rms >= 0) {
    boxes.push([armed ? 'rgba(0, 229, 255, 0.85)' : 'rgba(0, 229, 255, 0.35)', 0, Math.floor(h / 2) - 1, p.rms, 2]);
  }
  // Scale tick grid (-20 dBFS highlighted)
  for (const db of TICKS_DBFS) {
    const tx = Math.round(broadcastScaleNorm(db) * barW);
    boxes.push([db === -20 ? 'rgba(255,255,255,0.55)' : 'rgba(255,255,255,0.14)', tx, 0, 1, h]);
  }
  // Peak hold line
  if (p.hold >= 0) boxes.push(['#FFFFFF', Math.min(barW - 2, p.hold), 1, 2, h - 2]);
  boxes.push([p.lamp, w - 12, 2, 11, h - 4]);
  return boxes.filter((b) => b[3] > 0);
}

function standingBoxes(p: MeterPicture): Box[] {
  const { w, h, bar, colours } = p;
  const [zero, warn, hot] = [0, WARN, HOT].map((n) => standingY(h, n));
  const part = (from: number, to: number, color: string): Box => [color, 3, to, w - 6, Math.max(1, from - to)];
  const boxes: Box[] = [];
  if (colours >= 1) boxes.push(part(zero, colours > 1 ? warn : bar, '#00C853'));
  if (colours >= 2) boxes.push(part(warn, colours > 2 ? hot : bar, '#FFB000'));
  if (colours >= 3) boxes.push(part(hot, bar, '#FF2A2A'));
  if (p.hold >= 0) boxes.push(['#FFFFFF', 2, p.hold, w - 4, 2]);
  boxes.push([p.lamp, 2, 1, w - 4, 9]);
  return boxes;
}

export function drawMeter(ctx: CanvasRenderingContext2D, p: MeterPicture, dpr: number): void {
  if (typeof ctx.setTransform === 'function') ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  // One pixel over the edge: at 125 % the last one would only be covered in part.
  for (const [color, x, y, w, h] of [['#111419', 0, 0, p.w + 1, p.h + 1] as Box, ...(p.lying ? lyingBoxes(p) : standingBoxes(p))]) {
    ctx.fillStyle = color;
    ctx.fillRect(x, y, w, h);
  }
}
