import type { SidesSceneItem } from '../../ipc/intelligenceTypes';
import type { MarkupTool } from './SidesMarkupCanvas';

interface SidesToolbarProps {
  scenes: SidesSceneItem[];
  activeSceneNumber: string;
  rawPdfFallback: boolean;
  sidesZoomPct: number;
  autoFollowEnabled: boolean;
  autoFollowManualPaused: boolean;
  autoFollowDpcPaused: boolean;
  markupTool: MarkupTool;
  strokeCount: number;
  onSelectScene: (sceneNumber: string) => void;
  onToggleRawPdf: () => void;
  onZoomIn: () => void;
  onZoomOut: () => void;
  onToggleAutoFollow: () => void;
  onSetMarkupTool: (tool: MarkupTool) => void;
  onUndoStroke: () => void;
  onClearStrokes: () => void;
}

export function SidesToolbar({
  scenes,
  activeSceneNumber,
  rawPdfFallback,
  sidesZoomPct,
  autoFollowEnabled,
  autoFollowManualPaused,
  autoFollowDpcPaused,
  markupTool,
  strokeCount,
  onSelectScene,
  onToggleRawPdf,
  onZoomIn,
  onZoomOut,
  onToggleAutoFollow,
  onSetMarkupTool,
  onUndoStroke,
  onClearStrokes,
}: SidesToolbarProps) {
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-1 px-2 py-1 bg-bg-inset border-b border-border-hard font-mono text-[10px]">
        <div className="flex items-center gap-1">
          <select
            value={activeSceneNumber}
            onChange={(e) => onSelectScene(e.target.value)}
            aria-label="Sides Scene Selector"
            className="bg-bg-panel border border-border-soft px-1.5 py-0.5 text-[10px] text-text-primary"
          >
            {scenes.map((sc) => (
              <option key={sc.sceneNumber} value={sc.sceneNumber}>
                SC {sc.sceneNumber} {sc.revised ? '*' : ''}
              </option>
            ))}
          </select>
          <button
            type="button"
            onClick={onToggleRawPdf}
            className={`hw-key px-1.5 py-0.5 text-[9px] ${
              rawPdfFallback ? 'border-status-warn text-status-warn' : 'text-text-secondary'
            }`}
          >
            {rawPdfFallback ? 'SCRIPT PAGE' : 'RAW PDF'}
          </button>
          <button
            type="button"
            onClick={onZoomOut}
            aria-label="Zoom Sides Out"
            className="hw-key px-1.5 py-0.5 text-[9px] text-text-secondary"
            title="Q93: Decrease Sides font size"
          >
            A-
          </button>
          <span data-testid="sides-zoom-pct" className="text-[9px] text-text-muted tabular-nums">
            {sidesZoomPct}%
          </span>
          <button
            type="button"
            onClick={onZoomIn}
            aria-label="Zoom Sides In"
            className="hw-key px-1.5 py-0.5 text-[9px] text-text-secondary"
            title="Q93: Increase Sides font size"
          >
            A+
          </button>
        </div>

        <button
          type="button"
          onClick={onToggleAutoFollow}
          title="Follows the speaker from the lav meters. Name each lav after its character (e.g. LAV JUNE)."
          className={`hw-key px-2 py-0.5 text-[10px] font-bold ${
            autoFollowDpcPaused
              ? 'border-status-warn text-status-warn bg-bg-panel'
              : autoFollowEnabled && !autoFollowManualPaused
                ? 'border-status-ok text-status-ok bg-bg-panel'
                : 'border-border-active text-border-active'
          }`}
        >
          {autoFollowDpcPaused
            ? 'AUTO: DPC PAUSED'
            : autoFollowManualPaused
              ? 'RESUME AUTO-FOLLOW'
              : autoFollowEnabled
                ? 'AUTO-FOLLOW ON'
                : 'AUTO-FOLLOW'}
        </button>
      </div>

      {!rawPdfFallback && (
        <div className="flex items-center justify-between gap-1 px-2 py-1 bg-bg-panel border-b border-border-soft font-mono text-[9px]">
          <div className="flex items-center gap-1" role="group" aria-label="Sides Markup Tools">
            {(['read', 'pen', 'highlighter'] as MarkupTool[]).map((t) => (
              <button
                key={t}
                type="button"
                onClick={() => onSetMarkupTool(t)}
                className={`hw-key px-1.5 py-0.5 uppercase ${
                  markupTool === t ? 'border-border-active text-border-active bg-bg-inset' : 'text-text-muted'
                }`}
              >
                {t === 'read' ? 'READ' : t === 'pen' ? '✎ PEN' : '🖍 HILITE'}
              </button>
            ))}
          </div>
          <div className="flex items-center gap-1">
            <button
              type="button"
              disabled={strokeCount === 0}
              onClick={onUndoStroke}
              className="hw-key px-1.5 py-0.5 text-text-secondary"
            >
              UNDO
            </button>
            <button
              type="button"
              disabled={strokeCount === 0}
              onClick={onClearStrokes}
              className="hw-key px-1.5 py-0.5 text-text-secondary"
            >
              CLR INK
            </button>
          </div>
        </div>
      )}
    </>
  );
}
