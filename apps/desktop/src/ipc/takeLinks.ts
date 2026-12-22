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

function linkBlock(block: SidesDialogueBlock | undefined, tr: TakeTranscriptItem) {
  if (!block || block.takeLinks.some((l) => l.takeId === tr.takeId)) return block;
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
  const link = { takeId: tr.takeId, takeLabel: `T${String(tr.take).padStart(2, '0')}`, timecode: seg.timecode, offsetSec: seg.startSec };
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
