/** One printed word on a page; points from the page's top left corner. */
export interface PageWord {
  text: string;
  x: number;
  y: number;
  w: number;
  h: number;
  /** 1 on the right half of a sheet with two script pages, else 0. */
  half: number;
}

export interface PdfPageText {
  width: number;
  height: number;
  words: PageWord[];
}

/** The part of a pdf.js text item that is used here. */
export interface TextRun {
  str: string;
  transform: number[];
  width: number;
  height: number;
}

interface Letter {
  x: number;
  y: number;
  w: number;
  h: number;
  ch: string;
}

function mul(m: number[], t: number[]): number[] {
  return [
    m[0] * t[0] + m[2] * t[1],
    m[1] * t[0] + m[3] * t[1],
    m[0] * t[2] + m[2] * t[3],
    m[1] * t[2] + m[3] * t[3],
    m[0] * t[4] + m[2] * t[5] + m[4],
    m[1] * t[4] + m[3] * t[5] + m[5],
  ];
}

/** Letters of the upright runs. Slanted text (watermarks) is left out. */
function letters(runs: TextRun[], viewport: number[]): Letter[] {
  const out: Letter[] = [];
  for (const run of runs) {
    if (!run.str.trim()) continue;
    const t = mul(viewport, run.transform);
    if (t[0] <= 0 || Math.abs(t[1]) > 0.05 * t[0]) continue;
    const h = Math.hypot(t[2], t[3]) || run.height;
    const chars = [...run.str];
    const w = run.width / chars.length;
    chars.forEach((ch, i) => {
      if (ch.trim()) out.push({ x: t[4] + i * w, y: t[5] - h * 0.8, w, h, ch });
    });
  }
  return out;
}

/** The empty band down the middle of a sheet that carries two script pages, if there is one. */
function middleGap(ls: Letter[], width: number, height: number): number | null {
  if (width <= height * 1.1 || ls.length < 40) return null;
  const spans = ls.filter((l) => l.x + l.w > width * 0.3 && l.x < width * 0.7).sort((a, b) => a.x - b.x);
  let reach = width * 0.3;
  let best: [number, number] = [0, 0];
  for (const l of spans) {
    if (l.x - reach > best[1] - best[0]) best = [reach, l.x];
    reach = Math.max(reach, l.x + l.w);
  }
  if (width * 0.7 - reach > best[1] - best[0]) best = [reach, width * 0.7];
  return best[1] - best[0] >= width * 0.015 ? (best[0] + best[1]) / 2 : null;
}

/** Words of a page in reading order: the left half of a two-up sheet first, then line by line. */
export function pageWords(runs: TextRun[], viewport: number[], width: number, height: number): PageWord[] {
  const all = letters(runs, viewport);
  const gap = middleGap(all, width, height);
  const halves = gap === null ? [all] : [all.filter((l) => l.x < gap), all.filter((l) => l.x >= gap)];
  const words: PageWord[] = [];
  halves.forEach((part, half) => {
    const rows: Letter[][] = [];
    for (const l of [...part].sort((a, b) => a.y - b.y || a.x - b.x)) {
      const row = rows[rows.length - 1];
      if (row && Math.abs(row[0].y - l.y) < Math.max(1, l.h * 0.35)) row.push(l);
      else rows.push([l]);
    }
    for (const row of rows) {
      row.sort((a, b) => a.x - b.x);
      let last: PageWord | null = null;
      for (const l of row) {
        if (last && l.x - (last.x + last.w) <= l.h * 0.18) {
          last.text += l.ch;
          last.w = l.x + l.w - last.x;
        } else {
          last = { text: l.ch, x: l.x, y: l.y, w: l.w, h: l.h, half };
          words.push(last);
        }
      }
    }
  });
  return words;
}
