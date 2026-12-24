import { expect, it } from 'vitest';
import { callSheetPages } from '../ipc/pdfParts';
import type { PdfPlaces } from '../ipc/pdfPlaces';
import type { PdfPageText } from '../ipc/pdfWords';

const page = (words: number, text = 'x'): PdfPageText => ({
  width: 612, height: 792, words: Array.from({ length: words }, (_, i) => ({ text: i ? 'x' : text, x: 0, y: 0, w: 1, h: 1, half: 0 })),
});
const linesOn = (...pages: number[]): PdfPlaces => ({
  elements: Object.fromEntries(pages.map((p) => [`el-${p}`, [{ page: p, x: 0, y: 0, w: 1, h: 1, side: 'whole' as const }]])), scenes: {},
});

it('finds the call sheet in front of the sides with all its pages', () => {
  const pages = [page(900), page(330), page(120), page(7), page(200), page(210)];
  expect([...callSheetPages(pages, linesOn(4, 5))].sort()).toEqual([0, 1, 2]);
});

it('finds it behind the sides, and a small one by its name', () => {
  expect([...callSheetPages([page(30), page(200), page(90, 'CALLSHEET'), page(60)], linesOn(1))].sort()).toEqual([2, 3]);
});

it('never takes a page with a script line away from the script', () => {
  expect(callSheetPages([page(400, 'CALLSHEET'), page(200)], linesOn(0, 1)).size).toBe(0);
});

it('has nothing to separate without a script', () => {
  expect(callSheetPages([page(900), page(800)], linesOn()).size).toBe(0);
});
