import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { SidesDrawer } from '../components/sides/SidesDrawer';
import { adaptRustSidesDoc } from '../ipc/intelligenceAdapters';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useSlateStore } from '../stores/slateStore';
import callSheetPdf from './fixtures/sides_with_call_sheet.pdf?inline';
import callSheetDoc from './fixtures/sides_with_call_sheet.json?raw';

// The page itself is drawn by the browser; here it is about what lies on top of it.
vi.mock('../components/sides/pdf/PdfCanvas', () => ({ PdfCanvas: () => null }));
vi.mock('../ipc/pdfDocument', async (load) => {
  const real = await load<typeof import('../ipc/pdfDocument')>();
  return {
    ...real,
    openPdf: async (data: Uint8Array) => {
      const pdfjs = await import('pdfjs-dist/legacy/build/pdf.mjs');
      pdfjs.GlobalWorkerOptions.workerSrc = 'pdfjs-dist/legacy/build/pdf.worker.mjs';
      return pdfjs.getDocument({ data: data.slice(), verbosity: 0 }).promise;
    },
  };
});

const doc = adaptRustSidesDoc(JSON.parse(callSheetDoc));
const lineOf = (words: string) =>
  doc.scenes.flatMap((s) => s.elements).find((e) => (e.block?.lines.join(' ') ?? '').includes(words))?.id ?? '';
const scrolls: number[] = [];

beforeEach(() => {
  scrolls.length = 0;
  Object.defineProperty(HTMLElement.prototype, 'clientWidth', { configurable: true, value: 400 });
  HTMLElement.prototype.scrollTo = ((o: ScrollToOptions) => void scrolls.push(o.top ?? 0)) as typeof HTMLElement.prototype.scrollTo;
  useSlateStore.setState({ scene: '14' });
  useIntelligenceStore.setState({
    sidesDrawerOpen: true, sidesDoc: doc, showPdf: true, pinnedCues: [], activeElementId: null, autoFollowEnabled: true, autoFollowManualPaused: false,
    sidesPdf: Uint8Array.from(atob(callSheetPdf.split(',')[1]), (c) => c.charCodeAt(0)),
  });
});

describe('the original sides with the recorder on top', () => {
  it('shows every page, the call sheet too, and lights the spoken line on the page', async () => {
    render(<SidesDrawer />);
    const pages = await screen.findByRole('group', { name: 'Sides Pages' });
    expect(within(pages).getAllByRole('button').map((b) => b.textContent)).toEqual(['P1', 'P2 SC 12, 12A', 'P3 SC 14', 'P4 CALL SHEET']);

    const id = lineOf('Somebody cut the buoy');
    const before = scrolls.length;
    useIntelligenceStore.setState({ activeElementId: id });
    await waitFor(() => expect(document.querySelector('[data-active]')?.getAttribute('data-element')).toBe(id));
    expect(document.querySelector('[data-active]')?.closest('[data-page]')?.getAttribute('data-page')).toBe('2');
    expect(scrolls.length).toBeGreaterThan(before);

    // Looking something up on the call sheet stops the page from running away.
    fireEvent.click(within(pages).getByRole('button', { name: 'P4 CALL SHEET' }));
    expect(useIntelligenceStore.getState().autoFollowManualPaused).toBe(true);
    expect(screen.getByRole('button', { name: 'RESUME AUTO-FOLLOW' })).toBeInTheDocument();
  });

  it('pins a cue to a line on the page', async () => {
    render(<SidesDrawer />);
    await screen.findByRole('group', { name: 'Sides Pages' });
    const id = lineOf('Somebody cut the buoy');
    fireEvent.click(document.querySelector(`[data-element="${id}"]`) as Element);
    fireEvent.change(screen.getByLabelText('New Script Cue'), { target: { value: 'boom low' } });
    fireEvent.click(screen.getByRole('button', { name: 'Pin Script Cue' }));
    expect(screen.getByText('CUE: boom low')).toBeInTheDocument();
    expect(useIntelligenceStore.getState().pinnedCues[0].elementId).toBe(id);
  });

  it('says so when there is nothing on the pages to follow', async () => {
    useIntelligenceStore.setState({ sidesDoc: { ...doc, scenes: [] } });
    render(<SidesDrawer />);
    expect(await screen.findByText(/auto-follow cannot use them/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'P4 CALL SHEET' })).toBeInTheDocument();
  });
});
