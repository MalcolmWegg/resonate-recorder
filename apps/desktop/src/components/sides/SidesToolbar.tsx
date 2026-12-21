import type { SidesSceneItem } from '../../ipc/intelligenceTypes';
import { useLiveFollowStore } from '../../stores/liveFollowStore';
import type { MarkupTool } from './SidesMarkupCanvas';

interface SidesToolbarProps {
  scenes: SidesSceneItem[];
  activeSceneNumber: string;
  rawPdfFallback: boolean;
  sidesZoomPct: number;
  autoFollowEnabled: boolean;
  autoFollowManualPaused: boolean;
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
  const live = useLiveFollowStore();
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
          title={
            live.pack?.installed
              ? 'Follows the script by listening to the mix.'
              : 'Follows the speaker from the lav meters. Install LIVE FOLLOW to follow by the words.'
          }
          className={`hw-key px-2 py-0.5 text-[10px] font-bold ${
            live.state === 'paused' || live.state === 'error'
              ? 'border-status-warn text-status-warn bg-bg-panel'
              : autoFollowEnabled && !autoFollowManualPaused
                ? 'border-status-ok text-status-ok bg-bg-panel'
                : 'border-border-active text-border-active'
          }`}
        >
          {autoFollowManualPaused
            ? 'RESUME AUTO-FOLLOW'
            : !autoFollowEnabled
              ? 'AUTO-FOLLOW'
              : live.state === 'listening'
                ? 'AUTO: LISTENING'
                : live.state === 'following'
                  ? 'AUTO: FOLLOWING'
                  : live.state === 'paused'
                    ? 'AUTO: PAUSED'
                    : live.state === 'error'
                      ? 'AUTO: METERS ONLY'
                      : 'AUTO-FOLLOW ON'}
        </button>
        {live.pack?.supported && !live.pack.installed && (
          <button
            type="button"
            disabled={live.installing}
            onClick={() => void live.install()}
            className="hw-key px-1.5 py-0.5 text-[10px] font-mono text-text-secondary disabled:opacity-40"
            title="Download the live follow recogniser (about 60 MB, checksum-verified)"
          >
            {live.installing ? 'INSTALLING...' : 'INSTALL LIVE FOLLOW'}
          </button>
        )}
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
