import { describe, expect, it } from 'vitest';
import { adaptRustSidesDoc } from '../ipc/intelligenceAdapters';
import { findPlaces, pageLabel, type PdfPlaces } from '../ipc/pdfPlaces';
import { pageWords, type PdfPageText, type TextRun } from '../ipc/pdfWords';
import callSheetPdf from './fixtures/sides_with_call_sheet.pdf?inline';
import callSheetDoc from './fixtures/sides_with_call_sheet.json?raw';
import twoUpPdf from './fixtures/sides_two_up.pdf?inline';
import twoUpDoc from './fixtures/sides_two_up.json?raw';

async function read(dataUrl: string): Promise<PdfPageText[]> {
  const pdfjs = await import('pdfjs-dist/legacy/build/pdf.mjs');
  // Without a worker of its own the reader runs right here.
  pdfjs.GlobalWorkerOptions.workerSrc = 'pdfjs-dist/legacy/build/pdf.worker.mjs';
  const pdf = await pdfjs.getDocument({ data: Uint8Array.from(atob(dataUrl.split(',')[1]), (c) => c.charCodeAt(0)), verbosity: 0 }).promise;
  const pages: PdfPageText[] = [];
  for (let n = 1; n <= pdf.numPages; n += 1) {
    const page = await pdf.getPage(n);
    const view = page.getViewport({ scale: 1 });
    const runs = (await page.getTextContent()).items as TextRun[];
    pages.push({ width: view.width, height: view.height, words: pageWords(runs, view.transform, view.width, view.height) });
  }
  return pages;
}

const doc = (json: string) => adaptRustSidesDoc(JSON.parse(json));
const under = (pages: PdfPageText[], places: PdfPlaces, id: string) =>
  (places.elements[id] ?? [])
    .map((p) =>
      pages[p.page].words
        .filter((w) => w.x >= p.x - 1 && w.x + w.w <= p.x + p.w + 1 && w.y >= p.y - 1 && w.y + w.h <= p.y + p.h + 1)
        .map((w) => w.text)
        .join(' '),
    )
    .join(' / ');

describe.each([
  ['pages with a cover, a watermark and a call sheet', callSheetPdf, callSheetDoc],
  ['two script pages on one sheet', twoUpPdf, twoUpDoc],
])('script lines on the original pages: %s', (_, pdf, json) => {
  it('finds every line of every scene where it is printed', async () => {
    const pages = await read(pdf);
    const sides = doc(json);
    const places = findPlaces(sides, pages);
    expect(Object.keys(places.scenes).sort()).toEqual(['12', '12A', '14']);
    for (const sc of sides.scenes) {
      for (const el of sc.elements) {
        const printed = under(pages, places, el.id);
        const first = el.text ?? [el.block, el.left, el.right].map((b) => b?.lines[0] ?? '').join(' ');
        for (const word of first.split(/\s+/).filter(Boolean)) expect(printed, `${sc.sceneNumber} ${el.id}`).toContain(word);
      }
    }
    const last = sides.scenes[2].elements;
    expect(under(pages, places, last[last.length - 1].id)).toMatch(/^JUNE Then somebody .* be yours\.$/);
  });
});

it('names the page the call sheet is on', async () => {
  const pages = await read(callSheetPdf);
  const places = findPlaces(doc(callSheetDoc), pages);
  expect(pages.map((p, i) => pageLabel(i, p, places))).toEqual(['P1', 'P2 SC 12, 12A', expect.stringMatching(/^P3/), 'P4 CALL SHEET']);
});
