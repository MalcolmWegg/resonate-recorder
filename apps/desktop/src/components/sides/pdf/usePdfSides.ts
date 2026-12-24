import type { PDFDocumentProxy } from 'pdfjs-dist';
import { useEffect, useMemo, useState } from 'react';
import type { SidesDocumentItem } from '../../../ipc/intelligenceTypes';
import { openPdf, readPageText } from '../../../ipc/pdfDocument';
import { findPlaces, type PdfPlaces } from '../../../ipc/pdfPlaces';
import type { PdfPageText } from '../../../ipc/pdfWords';

export interface PdfSides {
  pdf: PDFDocumentProxy | null;
  pages: PdfPageText[];
  places: PdfPlaces;
  error: string | null;
}

/** The original sides, the text on each page, and where every script line is printed. */
export function usePdfSides(bytes: Uint8Array | null, doc: SidesDocumentItem): PdfSides {
  const [state, setState] = useState<{ pdf: PDFDocumentProxy | null; pages: PdfPageText[]; error: string | null }>({ pdf: null, pages: [], error: null });

  useEffect(() => {
    setState({ pdf: null, pages: [], error: null });
    if (!bytes?.length) return undefined;
    let stopped = false;
    let opened: PDFDocumentProxy | null = null;
    void (async () => {
      try {
        opened = await openPdf(bytes);
        const pages: PdfPageText[] = [];
        for (let i = 0; i < opened.numPages && !stopped; i += 1) pages.push(await readPageText(opened, i));
        if (!stopped) setState({ pdf: opened, pages, error: null });
      } catch (err) {
        if (!stopped) setState({ pdf: null, pages: [], error: String(err).replace(/^\w*(Error|Exception): /, '') });
      }
      if (stopped) void opened?.loadingTask.destroy();
    })();
    return () => {
      stopped = true;
      void opened?.loadingTask.destroy();
    };
  }, [bytes]);

  // Take links change the document object, never where the lines are printed.
  const script = useMemo(() => doc.scenes.map((s) => s.elements.map((e) => e.id).join()).join('|') + doc.title, [doc]);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const places = useMemo(() => findPlaces(doc, state.pages), [script, state.pages]);
  return { ...state, places };
}
