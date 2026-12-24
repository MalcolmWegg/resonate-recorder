import type { PDFDocumentProxy } from 'pdfjs-dist';
import { useEffect, useRef, useState } from 'react';

/** One printed page. Drawn when it comes near the screen, and dropped again when it is far. */
export function PdfCanvas({ pdf, index, width }: { pdf: PDFDocumentProxy; index: number; width: number }) {
  const ref = useRef<HTMLCanvasElement | null>(null);
  const [near, setNear] = useState(typeof IntersectionObserver === 'undefined');
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const el = ref.current;
    if (!el || typeof IntersectionObserver === 'undefined') return undefined;
    const io = new IntersectionObserver((es) => setNear(es[es.length - 1].isIntersecting), { rootMargin: '1200px 0px' });
    io.observe(el);
    return () => io.disconnect();
  }, []);

  useEffect(() => {
    const canvas = ref.current;
    if (!canvas || width <= 0) return undefined;
    if (!near) {
      canvas.width = 0;
      canvas.height = 0;
      return undefined;
    }
    let stop: (() => void) | null = null;
    let stopped = false;
    void (async () => {
      try {
        const page = await pdf.getPage(index + 1);
        if (stopped) return;
        const sharp = Math.min(2, window.devicePixelRatio || 1);
        const viewport = page.getViewport({ scale: (width * sharp) / page.getViewport({ scale: 1 }).width });
        // Drawn out of sight first, so a zoom step never shows an empty page.
        const next = document.createElement('canvas');
        next.width = Math.round(viewport.width);
        next.height = Math.round(viewport.height);
        const task = page.render({ canvas: next, viewport });
        stop = () => task.cancel();
        await task.promise;
        if (stopped) return;
        canvas.width = next.width;
        canvas.height = next.height;
        canvas.getContext('2d')?.drawImage(next, 0, 0);
        setError(null);
      } catch (err) {
        if (!stopped) setError(String(err));
      }
    })();
    return () => {
      stopped = true;
      stop?.();
    };
  }, [pdf, index, width, near]);

  return (
    <>
      <canvas ref={ref} data-testid={`pdf-page-${index + 1}`} className="absolute inset-0 w-full h-full" />
      {error && <div className="absolute inset-x-0 top-2 text-center font-mono text-[10px] text-[#B71C1C]">Page {index + 1} cannot be drawn: {error}</div>}
    </>
  );
}
