import type { PDFDocumentProxy } from 'pdfjs-dist';
import workerUrl from 'pdfjs-dist/legacy/build/pdf.worker.min.mjs?url';
import { pageWords, type PdfPageText, type TextRun } from './pdfWords';

/** Open the sides PDF. The reader is only loaded when there is a PDF to show. */
export async function openPdf(bytes: Uint8Array): Promise<PDFDocumentProxy> {
  const pdfjs = await import('pdfjs-dist/legacy/build/pdf.mjs');
  pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;
  const base = `${window.location.origin}/pdfjs/`;
  return pdfjs.getDocument({
    // The reader takes the bytes over: give it its own copy.
    data: bytes.slice(),
    cMapUrl: `${base}cmaps/`,
    cMapPacked: true,
    standardFontDataUrl: `${base}standard_fonts/`,
    wasmUrl: `${base}wasm/`,
    isEvalSupported: false,
  }).promise;
}

export async function readPageText(pdf: PDFDocumentProxy, index: number): Promise<PdfPageText> {
  const page = await pdf.getPage(index + 1);
  const view = page.getViewport({ scale: 1 });
  const content = await page.getTextContent();
  const runs = content.items.filter((i): i is typeof i & TextRun => 'str' in i);
  return { width: view.width, height: view.height, words: pageWords(runs, view.transform, view.width, view.height) };
}
