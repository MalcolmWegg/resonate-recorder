import { useEffect, useMemo, useState } from 'react';
import type { SidesDocumentItem, SidesSceneItem } from '../../ipc/intelligenceTypes';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import type { MarkupStroke, MarkupTool } from './SidesMarkupCanvas';
import { PdfSidesView } from './pdf/PdfSidesView';

interface Props {
  /** The sides PDF has call sheet pages of its own. */
  attached: boolean;
  scene: SidesSceneItem | null;
  zoomPct: number;
  tool: MarkupTool;
  strokes: Record<string, MarkupStroke[]>;
  onAddStroke: (key: string, stroke: MarkupStroke) => void;
  onPage: (inkKey: string) => void;
}

const nothing = () => undefined;

/** Where the script is, for a mixer who is reading the call sheet. */
function whereNow(scene: SidesSceneItem | null, activeId: string | null): string {
  if (!scene) return 'NO SIDES LOADED';
  const el = scene.elements.find((e) => e.id === activeId);
  const block = el?.block ?? el?.left;
  const said = block ? `${block.character}: ${block.lines.join(' ')}` : (el?.text ?? scene.heading);
  return `SC ${scene.sceneNumber}  ${said}`;
}

/**
 * The call sheet, laid over the script. The script stays where it is underneath and auto-follow
 * goes on, so one key brings the mixer back to the line being spoken.
 */
export function CallSheetView({ attached, scene, zoomPct, tool, strokes, onAddStroke, onPage }: Props) {
  const { sidesPdf, sidesDoc, callSheetPdf, callSheetName, activeElementId, setCallSheetOpen, removeCallSheetPdf } = useIntelligenceStore();
  const [wantAttached, setWantAttached] = useState(false);
  const fromSides = attached && (wantAttached || !callSheetPdf);
  const own = useMemo<SidesDocumentItem>(
    () => ({ title: callSheetName || 'Call sheet', revisionColor: 'White', twoUpDetected: false, watermarksStripped: 0, rawPdfAvailable: true, scenes: [] }),
    [callSheetName],
  );
  const bytes = fromSides ? sidesPdf : callSheetPdf;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') setCallSheetOpen(false); };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [setCallSheetOpen]);
  // Nothing (left) to show: never cover the script with an empty page.
  useEffect(() => { if (!bytes) setCallSheetOpen(false); }, [bytes, setCallSheetOpen]);
  if (!bytes) return null;

  const tab = (on: boolean) => `hw-key px-1.5 min-h-[24px] text-[10px] truncate max-w-[180px] ${on ? 'border-border-active text-border-active' : 'text-text-secondary'}`;
  return (
    <section aria-label="Call Sheet" className="absolute inset-0 z-30 flex flex-col bg-bg-base min-h-0">
      <button
        type="button"
        onClick={() => setCallSheetOpen(false)}
        title="Back to the script (Esc)"
        className="hw-key flex items-center gap-2 px-2 min-h-[40px] font-mono text-[11px] border-status-ok text-left"
      >
        <span className="font-bold text-status-ok whitespace-nowrap">◀ BACK TO SIDES</span>
        <span data-testid="call-sheet-where" className="truncate text-text-primary">{whereNow(scene, activeElementId)}</span>
      </button>
      <div className="flex items-center gap-1 px-2 py-1 bg-bg-panel border-b border-border-soft font-mono text-[10px]">
        {callSheetPdf && (
          <button type="button" aria-pressed={!fromSides} onClick={() => setWantAttached(false)} className={tab(!fromSides)}>{own.title}</button>
        )}
        {attached && (
          <button type="button" aria-pressed={fromSides} onClick={() => setWantAttached(true)} className={tab(fromSides)}>FROM THE SIDES</button>
        )}
        {!fromSides && (
          <button type="button" onClick={removeCallSheetPdf} aria-label="Remove Call Sheet" className="hw-key ml-auto px-1.5 min-h-[24px] text-[10px] text-text-muted">REMOVE</button>
        )}
      </div>
      <PdfSidesView
        key={fromSides ? 'sides' : 'own'}
        part="callsheet"
        bytes={bytes}
        doc={fromSides ? sidesDoc : own}
        sceneNumber={null}
        activeElementId={null}
        following={false}
        zoomPct={zoomPct}
        tracks={[]}
        cues={[]}
        tool={tool}
        strokes={strokes}
        onAddStroke={onAddStroke}
        onPage={onPage}
        onUserScroll={nothing}
        isRecording={false}
        onJumpToTake={nothing}
        onPinCue={nothing}
        onRemoveCue={nothing}
      />
    </section>
  );
}
