import type { SidesDialogueBlock, SidesDocumentItem, TakeTranscriptItem } from './intelligenceTypes';

/** Links kept per line: the newest few takes, so long days don't bury the script in buttons. */
const MAX_LINKS_PER_LINE = 3;
const MIN_MATCH = 0.6;

const words = (t: string) =>
  t
    .toLowerCase()
    .replace(/[^a-z0-9' ]+/g, ' ')
    .split(/\s+/)
    .filter(Boolean);

type Segment = TakeTranscriptItem['segments'][number];

/** Where in the phrase the line begins: one phrase can hold what several people said. */
function lineStart(seg: Segment, line: string[]): { timecode: string; offsetSec: number } {
  const heard = (seg.words ?? []).flatMap((w) => words(w.text).map((text) => ({ text, w })));
  let best = { score: 0, at: -1 };
  heard.forEach((_, at) => {
    const near = heard.slice(at, at + line.length + 2).map((h) => h.text);
    let from = 0;
    let score = 0;
    line.forEach((word, i) => {
      const found = near.indexOf(word, from);
      if (found < 0) return;
      // Nearer to its own place in the line is better, so it begins at the first word.
      score += 1 - Math.min(Math.abs(found - i), 5) * 0.1;
      from = found + 1;
    });
    if (score > best.score + 1e-9) best = { score, at };
  });
  const word = heard[best.at]?.w;
  // Never the time of one place with the timecode of another.
  return word?.timecode ? { timecode: word.timecode, offsetSec: word.startSec } : { timecode: seg.timecode, offsetSec: seg.startSec };
}

function linkBlock(block: SidesDialogueBlock | undefined, tr: TakeTranscriptItem) {
  if (!block) return block;
  const line = words(block.lines.join(' '));
  if (line.length === 0) return block;
  let best = -1;
  let bestScore = 0;
  tr.segments.forEach((seg, i) => {
    const heard = new Set(words(seg.text));
    const score = line.filter((w) => heard.has(w)).length / line.length;
    if (score > bestScore) {
      bestScore = score;
      best = i;
    }
  });
  const seg = tr.segments[best];
  if (!seg || bestScore < MIN_MATCH) return block;
  const link = { takeId: tr.takeId, takeLabel: `T${String(tr.take).padStart(2, '0')}`, ...lineStart(seg, line) };
  const known = block.takeLinks.find((l) => l.takeId === tr.takeId);
  if (known) {
    if (known.offsetSec === link.offsetSec && known.timecode === link.timecode) return block;
    return { ...block, takeLinks: block.takeLinks.map((l) => (l === known ? link : l)) };
  }
  return { ...block, takeLinks: [...block.takeLinks, link].slice(-MAX_LINKS_PER_LINE) };
}

/** Attach "▶ Txx @ timecode" links to every line of the transcript's scene that was spoken. */
export function linkTranscript(doc: SidesDocumentItem, tr: TakeTranscriptItem): SidesDocumentItem {
  const key = tr.scene.toUpperCase();
  let changed = false;
  const scenes = doc.scenes.map((sc) => {
    if (sc.sceneNumber.toUpperCase() !== key) return sc;
    const elements = sc.elements.map((el) => {
      const block = linkBlock(el.block, tr);
      const left = linkBlock(el.left, tr);
      const right = linkBlock(el.right, tr);
      if (block === el.block && left === el.left && right === el.right) return el;
      changed = true;
      return { ...el, block, left, right };
    });
    return { ...sc, elements };
  });
  return changed ? { ...doc, scenes } : doc;
}

/** Link every known transcript, oldest take first so the newest link is last on each line. */
export function linkAll(doc: SidesDocumentItem, transcripts: TakeTranscriptItem[]): SidesDocumentItem {
  return [...transcripts].sort((a, b) => a.take - b.take).reduce(linkTranscript, doc);
}
