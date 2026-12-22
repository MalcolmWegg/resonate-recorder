import type { PinnedCueItem, SidesDocumentItem, SidesElementItem } from './intelligenceTypes';

const words = (t: string) => t.toLowerCase().replace(/[^a-z0-9' ]+/g, ' ').split(/\s+/).filter(Boolean);

/** What a cue is pinned to: the speaker and the first words of the line (or the action text). */
export function anchorFor(el: SidesElementItem): string {
  const b = el.block ?? el.left;
  const text = b ? `${b.character} ${b.lines.join(' ')}` : (el.text ?? '');
  return words(text).slice(0, 10).join(' ');
}

function similarity(a: string, b: string): number {
  const wa = a.split(' ');
  const wb = new Set(b.split(' '));
  return wa.length ? wa.filter((w) => wb.has(w)).length / wa.length : 0;
}

/** After new pages arrive, move each cue to the line it was pinned on (ids are positional). */
export function remapCues(cues: PinnedCueItem[], doc: SidesDocumentItem): PinnedCueItem[] {
  return cues.map((cue) => {
    const scene = doc.scenes.find((s) => s.sceneNumber.toUpperCase() === cue.sceneNumber.toUpperCase());
    if (!scene || !cue.anchorText) return cue;
    let best: SidesElementItem | null = null;
    let bestScore = 0;
    for (const el of scene.elements) {
      const s = similarity(cue.anchorText, anchorFor(el));
      if (s > bestScore) {
        bestScore = s;
        best = el;
      }
    }
    return best && bestScore >= 0.5 ? { ...cue, elementId: best.id } : cue;
  });
}
