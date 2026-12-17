import { useState } from 'react';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useSlateStore } from '../../stores/slateStore';
import { useTakesStore } from '../../stores/takesStore';
import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';
import { SidesElementView } from './SidesElementView';

const REV_COLORS: Record<string, string> = {
  white: 'border-border-soft text-text-primary',
  blue: 'border-status-info text-status-info',
  pink: 'border-status-wild text-status-wild',
  yellow: 'border-status-warn text-status-warn',
  green: 'border-status-ok text-status-ok',
  goldenrod: 'border-status-warn text-status-warn',
};

/**
 * Collapsible right-side Production Sides drawer or detached Pop-Out monitor view
 * (`SIDES_INTEGRATION.md`, Q51–Q54). Auto-follows active Scene from `slateStore`.
 */
export function SidesDrawer() {
  const slateScene = useSlateStore((s) => s.scene);
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const tracks = useTracksStore((s) => s.tracks);
  const jumpToTakeAtOffset = useTakesStore((s) => s.jumpToTakeAtOffset);
  const {
    sidesDrawerOpen,
    sidesPopOut,
    rawPdfFallback,
    sidesDoc,
    pinnedCues,
    autoFollowEnabled,
    autoFollowManualPaused,
    autoFollowDpcPaused,
    activeElementId,
    nextSpeakerLabel,
    toggleSidesDrawer,
    toggleSidesPopOut,
    toggleRawPdfFallback,
    setSidesImportOpen,
    toggleAutoFollow,
    pauseAutoFollowFromScroll,
    resumeAutoFollow,
    pinScriptCue,
    removeScriptCue,
  } = useIntelligenceStore();

  const [manualScene, setManualScene] = useState<string | null>(null);

  if (!sidesDrawerOpen) return null;

  const autoMatched = sidesDoc.scenes.find(
    (sc) => sc.sceneNumber.toUpperCase() === slateScene.toUpperCase(),
  );
  const activeScene =
    (manualScene ? sidesDoc.scenes.find((sc) => sc.sceneNumber === manualScene) : undefined) ??
    autoMatched ??
    sidesDoc.scenes[0] ??
    null;

  const revClass = REV_COLORS[sidesDoc.revisionColor] ?? REV_COLORS.white;
  const shellClass = sidesPopOut
    ? 'fixed inset-4 z-40 flex flex-col bg-bg-base border-2 border-border-active shadow-2xl'
    : 'w-[360px] shrink-0 flex flex-col bg-bg-base border-l border-border-hard min-h-0';

  return (
    <aside aria-label="Production Sides Panel" className={shellClass}>
      <div className="flex items-center justify-between gap-1 px-2 py-1.5 bg-bg-panel border-b border-border-hard">
        <div className="flex items-center gap-1.5 min-w-0">
          <span className="font-mono text-xs font-bold uppercase text-text-primary truncate">
            SIDES
          </span>
          <span className={`px-1 py-0.5 border font-mono text-[9px] uppercase ${revClass}`}>
            {sidesDoc.revisionColor}
          </span>
          {sidesDoc.twoUpDetected && (
            <span className="px-1 py-0.5 border border-border-soft font-mono text-[9px] text-text-muted">
              2-UP
            </span>
          )}
        </div>
        <div className="flex items-center gap-1">
          <button
            type="button"
            disabled={isRecording}
            onClick={() => setSidesImportOpen(true)}
            className="hw-key px-1.5 py-0.5 text-[10px] font-mono text-text-secondary"
          >
            IMPORT
          </button>
          <button
            type="button"
            onClick={toggleSidesPopOut}
            className={`hw-key px-1.5 py-0.5 text-[10px] font-mono ${
              sidesPopOut ? 'border-border-active text-border-active' : 'text-text-secondary'
            }`}
            title="Detach Sides into Pop-Out view for 2nd monitor"
          >
            {sidesPopOut ? 'DOCK' : 'POP-OUT'}
          </button>
          <button
            type="button"
            onClick={toggleSidesDrawer}
            aria-label="Close Sides Drawer"
            className="hw-key px-1.5 py-0.5 text-[10px] font-mono text-text-muted"
          >
            ×
          </button>
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-1 px-2 py-1 bg-bg-inset border-b border-border-hard font-mono text-[10px]">
        <div className="flex items-center gap-1">
          <select
            value={activeScene?.sceneNumber ?? ''}
            onChange={(e) => setManualScene(e.target.value)}
            aria-label="Sides Scene Selector"
            className="bg-bg-panel border border-border-soft px-1.5 py-0.5 text-[10px] text-text-primary"
          >
            {sidesDoc.scenes.map((sc) => (
              <option key={sc.sceneNumber} value={sc.sceneNumber}>
                SC {sc.sceneNumber} {sc.revised ? '*' : ''}
              </option>
            ))}
          </select>
          <button
            type="button"
            onClick={toggleRawPdfFallback}
            className={`hw-key px-1.5 py-0.5 text-[9px] ${
              rawPdfFallback ? 'border-status-warn text-status-warn' : 'text-text-secondary'
            }`}
          >
            {rawPdfFallback ? 'CLEAN TEXT' : 'RAW PDF'}
          </button>
        </div>
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={autoFollowManualPaused ? resumeAutoFollow : toggleAutoFollow}
            className={`hw-key px-1.5 py-0.5 text-[9px] ${
              autoFollowDpcPaused
                ? 'border-status-warn text-status-warn'
                : autoFollowEnabled && !autoFollowManualPaused
                  ? 'border-status-ok text-status-ok'
                  : 'text-text-muted'
            }`}
            title="Live Whisper auto-follow (pauses on manual scroll or DPC > 1ms)"
          >
            {autoFollowDpcPaused
              ? 'AUTO: DPC PAUSED'
              : autoFollowManualPaused
                ? 'RESUME FOLLOW'
                : autoFollowEnabled
                  ? 'FOLLOW ON'
                  : 'FOLLOW OFF'}
          </button>
          <span className="text-[9px] text-status-ok" title="Boom Op LAN Companion synced">
            LAN SYNC
          </span>
        </div>
      </div>

      {nextSpeakerLabel && (
        <div className="px-2 py-1 bg-bg-panel border-b border-border-soft font-mono text-[10px] text-status-accent font-bold">
          {nextSpeakerLabel}
        </div>
      )}

      {rawPdfFallback ? (
        <div className="flex-1 p-3 overflow-y-auto font-mono text-xs text-text-secondary bg-bg-inset">
          <div className="border border-border-hard bg-bg-panel p-3 space-y-2">
            <div className="text-[10px] uppercase text-status-warn font-bold">
              RAW PDF FALLBACK VIEW — {sidesDoc.title}
            </div>
            <p className="text-[11px] text-text-muted">
              Original unmodified page preview ({sidesDoc.watermarksStripped} watermarks detected in
              clean mode). Toggle CLEAN TEXT to return to color-coded interactive sides.
            </p>
            {activeScene && (
              <div className="border-t border-border-soft pt-2 text-[11px] text-text-primary">
                <div className="font-bold">
                  {activeScene.sceneNumber} {activeScene.heading}
                </div>
              </div>
            )}
          </div>
        </div>
      ) : (
        <div
          onScroll={pauseAutoFollowFromScroll}
          className="flex-1 overflow-y-auto p-2 flex flex-col gap-1.5 min-h-0"
        >
          {activeScene ? (
            <>
              <div className="font-mono text-[11px] font-bold uppercase text-text-primary border-b border-border-hard pb-1">
                SCENE {activeScene.sceneNumber} — {activeScene.heading}
              </div>
              {activeScene.elements.map((el) => (
                <SidesElementView
                  key={el.id}
                  sceneNumber={activeScene.sceneNumber}
                  element={el}
                  tracks={tracks}
                  cues={pinnedCues.filter((c) => c.elementId === el.id)}
                  isActive={activeElementId === el.id}
                  isRecording={isRecording}
                  onPinCue={(sc, elId, txt) => pinScriptCue(sc, elId, txt)}
                  onRemoveCue={removeScriptCue}
                  onJumpToTake={(takeId, sec) => jumpToTakeAtOffset(takeId, sec, isRecording)}
                />
              ))}
            </>
          ) : (
            <div className="font-mono text-xs text-text-muted p-2">
              No scenes loaded. Click IMPORT to load PDF/FDX Sides or Call Sheet CSV.
            </div>
          )}
        </div>
      )}
    </aside>
  );
}
