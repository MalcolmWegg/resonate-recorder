import type { SidesDialogueBlock, SidesDocumentItem, SidesElementItem } from './intelligenceTypes';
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
  /** Scene number -> its headings, first one first (a scene can go on further back). */
  scenes: Record<string, PdfPlace[]>;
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

const partsOf = (el: SidesElementItem): [string[], PlaceSide][] =>
  el.kind === 'action'
    ? [[keysOf(el.text ?? ''), 'whole']]
    : ([[el.block, 'whole'], [el.left, 'left'], [el.right, 'right']] as [SidesDialogueBlock | undefined, PlaceSide][])
        .filter((p): p is [SidesDialogueBlock, PlaceSide] => Boolean(p[0]))
        .map(([b, side]) => [blockKeys(b), side]);

/** Heading the reader gives to lines before the first scene heading: it is not printed. */
const NOT_PRINTED = 'OPENING';
const HEADING = /^(INT\.?|EXT\.?|I\/E|E\/I)([./\s]|$)/i;

interface Step {
  order: number;
  scene: string;
  heading: boolean;
  /** Null for the first heading of a scene. */
  id: string | null;
  parts: [string[], PlaceSide][];
}

/** Headings and lines in the order they are printed: line ids count up through the pages. */
function printedOrder(doc: SidesDocumentItem): Step[] {
  const steps: Step[] = [];
  const count = (el: SidesElementItem) => Number(/(\d+)$/.exec(el.id)?.[1] ?? NaN);
  let order = 0;
  for (const sc of doc.scenes) {
    const scene = sc.sceneNumber;
    const first = sc.elements.length ? count(sc.elements[0]) : NaN;
    if (!Number.isNaN(first)) order = first - 0.5;
    if (sc.heading !== NOT_PRINTED) steps.push({ order, scene, heading: true, id: null, parts: [[keysOf(sc.heading), 'whole']] });
    for (const el of sc.elements) {
      const n = count(el);
      order = Number.isNaN(n) ? order : n;
      steps.push({ order, scene, heading: el.kind === 'action' && HEADING.test(el.text ?? ''), id: el.id, parts: partsOf(el) });
    }
  }
  return steps.sort((a, b) => a.order - b.order);
}

interface Spot {
  step: number;
  hits: number[];
  /** Words matched by the best chain that ends here, and the spot before it. */
  sum: number;
  before: Spot | null;
}

/** Pages between two neighbours that cost nothing, and the most a bigger jump costs (in words). */
const FREE_LEAVES = 2;
const MAX_JUMP = 3;
/** What a word in between costs: a speech starts at its own name, not at the one before. */
const LOOSE = 0.05;

/**
 * The clear places that agree with each other on the order of the script. Sets and lines are
 * printed more than once (call sheet, scene list, a page twice), so no single place is trusted:
 * the chain that explains the most words wins, and the one that stays together on a tie.
 */
function chain(stream: StreamWord[], steps: Step[]): Map<number, number[]> {
  const at = new Map<string, number[]>();
  stream.forEach((w, i) => at.set(w.key, [...(at.get(w.key) ?? []), i]));
  const spots: Spot[] = [];
  let best = null as Spot | null;
  steps.forEach((step, n) => {
    const keys = step.parts[0]?.[0] ?? [];
    if (keys.length < 3) return;
    const known = spots.length;
    for (const start of at.get(keys[0]) ?? []) {
      const hits = walk(stream, keys, start, stream.length);
      if (hits.length < keys.length * CLEAR) continue;
      const worth = hits.length - LOOSE * (hits[hits.length - 1] - start + 1 - hits.length);
      const spot: Spot = { step: n, hits, sum: worth, before: null };
      for (let i = 0; i < known; i += 1) {
        const last = spots[i].hits[spots[i].hits.length - 1];
        if (last >= start) continue;
        const jump = Math.min(MAX_JUMP, Math.max(0, stream[start].leaf - stream[last].leaf - FREE_LEAVES));
        const sum = spots[i].sum + worth - jump;
        if (sum > spot.sum) Object.assign(spot, { sum, before: spots[i] });
      }
      spots.push(spot);
      if (!best || spot.sum > best.sum) best = spot;
    }
  });
  const out = new Map<number, number[]>();
  for (let s: Spot | null = best; s; s = s.before) out.set(s.step, s.hits);
  return out;
}

/** Find every element of the script on the printed pages. */
export function findPlaces(doc: SidesDocumentItem, pages: PdfPageText[]): PdfPlaces {
  const stream: StreamWord[] = pages.flatMap((p, page) =>
    p.words.map((w) => ({ ...w, page, leaf: page * 2 + w.half, key: keyOf(w.text) })).filter((w) => w.key),
  );
  const out: PdfPlaces = { elements: {}, scenes: {} };
  const steps = printedOrder(doc);
  const fixed = chain(stream, steps);
  const ends: number[] = [];
  let end = stream.length;
  for (let i = steps.length - 1; i >= 0; i -= 1) {
    ends[i] = end;
    end = fixed.get(i)?.[0] ?? end;
  }
  // Short lines, and lines that are not printed quite as they were read, lie in between.
  let cursor = 0;
  steps.forEach((step, i) => {
    let next = cursor;
    step.parts.forEach(([keys, side], n) => {
      const hits = (n === 0 && fixed.get(i)) || locate(stream, keys, cursor, ends[i]);
      if (!hits) return;
      const places = placesOf(stream, hits, side);
      if (step.heading) out.scenes[step.scene] = [...(out.scenes[step.scene] ?? []), places[0]];
      if (step.id) out.elements[step.id] = [...(out.elements[step.id] ?? []), ...places];
      next = Math.max(next, hits[hits.length - 1] + 1);
    });
    cursor = next;
  });
  return out;
}

/** What to call a page in the page list. */
export function pageLabel(index: number, page: PdfPageText | undefined, places: PdfPlaces): string {
  const scenes = Object.entries(places.scenes).filter(([, ps]) => ps.some((p) => p.page === index)).map(([n]) => n);
  if (scenes.length) return `P${index + 1} SC ${scenes.join(', ')}`;
  const text = page?.words.map((w) => w.text).join(' ') ?? '';
  return /call\s*sheet/i.test(text) ? `P${index + 1} CALL SHEET` : `P${index + 1}`;
}
