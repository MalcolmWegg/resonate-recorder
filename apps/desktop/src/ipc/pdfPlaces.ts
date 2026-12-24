import type { SidesDialogueBlock, SidesDocumentItem } from './intelligenceTypes';
import type { PageWord, PdfPageText } from './pdfWords';

export type PlaceSide = 'whole' | 'left' | 'right';

/** Where (part of) a script element is printed. `page` counts from 0; points from the top left. */
export interface PdfPlace {
  page: number;
  x: number;
  y: number;
  w: number;
  h: number;
  side: PlaceSide;
}

export interface PdfPlaces {
  /** Element id -> its places (more than one when it runs over a page or is dual dialogue). */
  elements: Record<string, PdfPlace[]>;
  /** Scene number -> its heading. */
  scenes: Record<string, PdfPlace>;
}

interface StreamWord extends PageWord {
  page: number;
  /** Counts script pages: two to a two-up sheet. */
  leaf: number;
  key: string;
}

/** Words that may stand between two words of one element: the other half of dual dialogue. */
const SKIP = 7;
/** The same over a page break: footer, header, (MORE), the repeated name. */
const SKIP_PAGE = 30;
const ENOUGH = 0.6;
const CLEAR = 0.85;

const keyOf = (w: string) => w.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');
const keysOf = (text: string) => text.split(/\s+/).map(keyOf).filter(Boolean);

/** The words of `keys` found in order from `start`; the stream positions. */
function walk(stream: StreamWord[], keys: string[], start: number, end: number): number[] {
  const hits: number[] = [];
  let at = start;
  for (const key of keys) {
    const here = hits.length ? stream[hits[hits.length - 1]].leaf : stream[start].leaf;
    const turn = at < end && stream[at].leaf !== here;
    const near = Math.min(end, at + SKIP);
    const far = Math.min(end, at + (turn || stream[Math.min(at + SKIP, end - 1)].leaf !== here ? SKIP_PAGE : SKIP));
    let found = -1;
    for (let i = at; i < Math.max(near, far); i += 1) {
      if (stream[i].key === key) {
        found = i;
        break;
      }
    }
    if (found < 0) continue;
    hits.push(found);
    at = found + 1;
  }
  return hits;
}

/** First clear place of `keys` in [from, end), else the best one that is good enough. */
function locate(stream: StreamWord[], keys: string[], from: number, end: number): number[] | null {
  if (!keys.length) return null;
  let best: number[] | null = null;
  for (let s = from; s < end; s += 1) {
    if (stream[s].key !== keys[0] && stream[s].key !== keys[1]) continue;
    const hits = walk(stream, keys, s, end);
    if (hits.length >= keys.length * CLEAR) return hits;
    if (hits.length >= keys.length * ENOUGH && hits.length > (best?.length ?? 0)) best = hits;
  }
  return best;
}

function placesOf(stream: StreamWord[], hits: number[], side: PlaceSide): PdfPlace[] {
  const out: PdfPlace[] = [];
  let leaf = -1;
  for (const i of hits) {
    const w = stream[i];
    const p = out[out.length - 1];
    if (!p || w.leaf !== leaf) {
      leaf = w.leaf;
      out.push({ page: w.page, x: w.x, y: w.y, w: w.w, h: w.h, side });
      continue;
    }
    const right = Math.max(p.x + p.w, w.x + w.w);
    const bottom = Math.max(p.y + p.h, w.y + w.h);
    p.x = Math.min(p.x, w.x);
    p.y = Math.min(p.y, w.y);
    p.w = right - p.x;
    p.h = bottom - p.y;
  }
  return out;
}

const blockKeys = (b: SidesDialogueBlock) => keysOf([b.character, b.parenthetical ?? '', ...b.lines].join(' '));

/** Find every element of the script on the printed pages, in the order of the script. */
export function findPlaces(doc: SidesDocumentItem, pages: PdfPageText[]): PdfPlaces {
  const stream: StreamWord[] = pages.flatMap((p, page) =>
    p.words.map((w) => ({ ...w, page, leaf: page * 2 + w.half, key: keyOf(w.text) })).filter((w) => w.key),
  );
  const out: PdfPlaces = { elements: {}, scenes: {} };
  const starts: (number | null)[] = [];
  let from = 0;
  for (const sc of doc.scenes) {
    const hits = locate(stream, keysOf(sc.heading), from, stream.length);
    starts.push(hits ? hits[0] : null);
    if (!hits) continue;
    [out.scenes[sc.sceneNumber]] = placesOf(stream, hits, 'whole');
    from = hits[hits.length - 1] + 1;
  }
  let cursor = 0;
  doc.scenes.forEach((sc, i) => {
    cursor = Math.max(cursor, starts[i] ?? 0);
    const end = starts.slice(i + 1).find((s) => s !== null) ?? stream.length;
    for (const el of sc.elements) {
      const parts: [string[], PlaceSide][] =
        el.kind === 'action'
          ? [[keysOf(el.text ?? ''), 'whole']]
          : ([[el.block, 'whole'], [el.left, 'left'], [el.right, 'right']] as [SidesDialogueBlock | undefined, PlaceSide][])
              .filter((p): p is [SidesDialogueBlock, PlaceSide] => Boolean(p[0]))
              .map(([b, side]) => [blockKeys(b), side]);
      let next = cursor;
      for (const [keys, side] of parts) {
        const hits = locate(stream, keys, cursor, end);
        if (!hits) continue;
        out.elements[el.id] = [...(out.elements[el.id] ?? []), ...placesOf(stream, hits, side)];
        next = Math.max(next, hits[hits.length - 1] + 1);
      }
      cursor = next;
    }
  });
  return out;
}

/** What to call a page in the page list. */
export function pageLabel(index: number, page: PdfPageText | undefined, places: PdfPlaces): string {
  const scenes = Object.entries(places.scenes).filter(([, p]) => p.page === index).map(([n]) => n);
  if (scenes.length) return `P${index + 1} SC ${scenes.join(', ')}`;
  const text = page?.words.map((w) => w.text).join(' ') ?? '';
  return /call\s*sheet/i.test(text) ? `P${index + 1} CALL SHEET` : `P${index + 1}`;
}
