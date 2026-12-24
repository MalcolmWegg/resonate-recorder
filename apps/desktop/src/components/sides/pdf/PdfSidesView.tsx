import { useEffect, useMemo, useRef, useState } from 'react';
import type { PinnedCueItem, SidesDocumentItem } from '../../../ipc/intelligenceTypes';
import { callSheetPages } from '../../../ipc/pdfParts';
import { pageLabel } from '../../../ipc/pdfPlaces';
import type { TrackInfo } from '../../../ipc/types';
import { SidesMarkupCanvas, type MarkupStroke, type MarkupTool } from '../SidesMarkupCanvas';
import { PdfCanvas } from './PdfCanvas';
import { PdfLineMark, type LineActions } from './PdfLineMark';
import { usePdfSides } from './usePdfSides';

interface Props extends LineActions {
  bytes: Uint8Array;
  doc: SidesDocumentItem;
  sceneNumber: string | null;
  activeElementId: string | null;
  following: boolean;
  zoomPct: number;
  tracks: TrackInfo[];
  cues: PinnedCueItem[];
  tool: MarkupTool;
  strokes: Record<string, MarkupStroke[]>;
  onAddStroke: (key: string, stroke: MarkupStroke) => void;
  onPage: (inkKey: string) => void;
  onUserScroll: () => void;
  /** Script pages and call sheet pages are never mixed. */
  part: 'script' | 'callsheet';
  /** Whether this PDF brings a call sheet along; only told once the pages are read. */
  onCallSheet?: (has: boolean) => void;
}

// Not Space: that starts a take.
const SCROLL_KEYS = ['PageUp', 'PageDown', 'ArrowUp', 'ArrowDown', 'Home', 'End'];

/** Ink belongs to a page of this PDF. */
export const inkKey = (title: string, page: number) => `${title}::pdf-${page + 1}`;

/** The original sides, call sheet and all, with the recorder's marks on top. */
export function PdfSidesView(p: Props) {
  const { pdf, pages, places, error } = usePdfSides(p.bytes, p.doc);
  const shown = useMemo(() => {
    const sheet = callSheetPages(pages, places);
    // A PDF without script lines is one thing: show all of it.
    return pages.map((_, i) => i).filter((i) => sheet.size === 0 || sheet.has(i) === (p.part === 'callsheet'));
  }, [pages, places, p.part]);
  const box = useRef<HTMLDivElement | null>(null);
  const [room, setRoom] = useState(0);
  const [page, setPage] = useState(0);
  const [open, setOpen] = useState<string | null>(null);
  const width = Math.max(0, Math.round((room * p.zoomPct) / 100));

  useEffect(() => {
    const el = box.current;
    if (!el) return undefined;
    const measure = () => setRoom(el.clientWidth - 16);
    measure();
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(measure) : null;
    ro?.observe(el);
    return () => ro?.disconnect();
  }, []);

  const { onPage, onCallSheet } = p;
  useEffect(() => { if (pages.length) onCallSheet?.(shown.length < pages.length); }, [onCallSheet, pages, shown]);
  useEffect(() => setPage(shown[0] ?? 0), [shown]);
  useEffect(() => onPage(inkKey(p.doc.title, page)), [onPage, p.doc.title, page]);

  const goTo = (index: number, y = 0, middle = false) => {
    const el = box.current;
    const sheet = el?.querySelector<HTMLElement>(`[data-page="${index}"]`);
    if (!el || !sheet) return;
    const top = sheet.offsetTop + (y / pages[index].height) * sheet.offsetHeight - (middle ? el.clientHeight * 0.4 : 8);
    if (typeof el.scrollTo === 'function') el.scrollTo({ top: Math.max(0, top), behavior: 'smooth' });
  };

  const heading = p.sceneNumber ? places.scenes[p.sceneNumber]?.[0] : undefined;
  useEffect(() => {
    if (heading && width > 0) goTo(heading.page, heading.y);
    // Only a new scene or a new PDF moves the page.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [p.sceneNumber, places, width > 0]);

  const spot = p.activeElementId ? places.elements[p.activeElementId]?.[0] : undefined;
  useEffect(() => {
    if (p.following && spot && width > 0) goTo(spot.page, spot.y, true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [p.following, spot, width > 0]);

  const marks = useMemo(
    () => p.doc.scenes.flatMap((sc) => sc.elements.flatMap((el) => (places.elements[el.id] ?? []).map((place, i) => ({ sc: sc.sceneNumber, el, place, first: i === 0 })))),
    [p.doc, places],
  );
  const onScroll = () => {
    const el = box.current;
    if (!el) return;
    const mid = el.scrollTop + el.clientHeight * 0.4;
    const sheets = [...el.querySelectorAll<HTMLElement>('[data-page]')];
    const at = sheets.findIndex((s) => s.offsetTop + s.offsetHeight > mid);
    setPage(shown[at < 0 ? shown.length - 1 : at] ?? 0);
  };

  return (
    <div className="flex-1 flex flex-col min-h-0">
      {pages.length > 0 && (
        <div className="flex flex-wrap gap-1 px-2 py-1 bg-bg-panel border-b border-border-soft max-h-[64px] overflow-y-auto" role="group" aria-label={p.part === 'script' ? 'Sides Pages' : 'Call Sheet Pages'}>
          {shown.map((i) => (
            <button key={i} type="button" aria-pressed={i === page} onClick={() => { p.onUserScroll(); goTo(i); }} className={`hw-key px-1.5 min-h-[24px] text-[9px] font-mono ${i === page ? 'border-border-active text-border-active' : 'text-text-secondary'}`}>
              {pageLabel(i, pages[i], places)}
            </button>
          ))}
        </div>
      )}
      {p.part === 'script' && pages.length > 0 && marks.length === 0 && (
        <div role="status" className="px-2 py-1 bg-bg-panel border-b border-border-soft font-mono text-[10px] text-status-warn">
          No script lines can be read on these pages, so auto-follow cannot use them.
        </div>
      )}
      <div
        ref={box}
        tabIndex={0}
        aria-label={p.part === 'script' ? 'Original Sides Pages' : 'Original Call Sheet Pages'}
        onScroll={onScroll}
        onWheel={p.onUserScroll}
        onTouchMove={p.tool === 'read' ? p.onUserScroll : undefined}
        onKeyDown={(e) => { if (SCROLL_KEYS.includes(e.key) && e.target === e.currentTarget) p.onUserScroll(); }}
        className="relative flex-1 overflow-auto bg-[#77736A] p-2 min-h-0 focus:outline-none"
      >
        {error && <div role="alert" className="p-3 bg-bg-panel font-mono text-xs text-status-rec">The PDF cannot be shown: {error}</div>}
        {!pdf && !error && <div className="p-3 font-mono text-xs text-white">Opening the PDF...</div>}
        {pdf && width > 0 && shown.map((i) => (
          <div key={i} data-page={i} className="relative bg-white shadow-md mb-2 mx-auto" style={{ width, height: (width * pages[i].height) / pages[i].width }}>
            <PdfCanvas pdf={pdf} index={i} width={width} />
            {marks.filter((m) => m.place.page === i).map((m) => (
              <PdfLineMark
                key={`${m.el.id}-${m.place.side}-${Math.round(m.place.x)}-${Math.round(m.place.y)}`}
                sceneNumber={m.sc}
                element={m.el}
                place={m.place}
                first={m.first}
                page={pages[i]}
                active={m.el.id === p.activeElementId}
                open={open === m.el.id}
                onOpen={() => setOpen((o) => (o === m.el.id ? null : m.el.id))}
                tracks={p.tracks}
                cues={p.cues.filter((c) => c.elementId === m.el.id)}
                isRecording={p.isRecording}
                onJumpToTake={p.onJumpToTake}
                onPinCue={p.onPinCue}
                onRemoveCue={p.onRemoveCue}
              />
            ))}
            <SidesMarkupCanvas tool={p.tool} penColor="#D32F2F" strokes={p.strokes[inkKey(p.doc.title, i)] ?? []} onAddStroke={(s) => p.onAddStroke(inkKey(p.doc.title, i), s)} />
          </div>
        ))}
      </div>
    </div>
  );
}
