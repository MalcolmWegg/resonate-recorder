import type { PdfPlaces } from './pdfPlaces';
import type { PdfPageText } from './pdfWords';

/** More words than a script page holds. */
const FULL_PAGE = 320;
/** Fewer words than this: a cover or a divider, not the back of a call sheet. */
const SOME_TEXT = 40;

/**
 * The pages of a sides PDF that are call sheet, not script. A page with a script line on it is
 * never one of them, and without any script line there is nothing to separate.
 */
export function callSheetPages(pages: PdfPageText[], places: PdfPlaces): Set<number> {
  const script = new Set([...Object.values(places.elements), ...Object.values(places.scenes)].flat().map((p) => p.page));
  const out = new Set<number>();
  if (script.size === 0) return out;
  pages.forEach((page, i) => {
    if (script.has(i)) return;
    const named = /call\s*sheet/i.test(page.words.map((w) => w.text).join(' '));
    if (named || page.words.length >= FULL_PAGE) out.add(i);
  });
  // Its other pages (maps, notes, advance schedule) are next to it.
  const joins = (i: number) => !script.has(i) && !out.has(i) && pages[i].words.length >= SOME_TEXT;
  for (let i = 1; i < pages.length; i += 1) if (out.has(i - 1) && joins(i)) out.add(i);
  for (let i = pages.length - 2; i >= 0; i -= 1) if (out.has(i + 1) && joins(i)) out.add(i);
  return out;
}
