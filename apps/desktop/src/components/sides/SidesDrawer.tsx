import { cmdOpenPopoutWindow } from '../../ipc/commands';
import { loadSidesMarkup, onSidesMarkup, saveSidesMarkup } from '../../stores/sidesPrefs';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { resolveActiveScene } from '../../ipc/companionSides';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useLiveFollowStore } from '../../stores/liveFollowStore';
import { useSlateStore } from '../../stores/slateStore';
import { useTakesStore } from '../../stores/takesStore';
import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';
import { CallSheetView } from './CallSheetView';
import { PdfSidesView } from './pdf/PdfSidesView';
import { SidesElementView } from './SidesElementView';
import { SidesMarkupCanvas, type MarkupStroke, type MarkupTool } from './SidesMarkupCanvas';
import { SidesToolbar } from './SidesToolbar';

const REV_COLORS: Record<string, string> = {
  white: 'border-border-soft text-text-primary',
  blue: 'border-status-info text-status-info',
  pink: 'border-status-wild text-status-wild',
  yellow: 'border-status-warn text-status-warn',
  green: 'border-status-ok text-status-ok',
  goldenrod: 'border-status-warn text-status-warn',
};

export function SidesDrawer({ mode = 'drawer' }: { mode?: 'drawer' | 'full' }) {
  const slateScene = useSlateStore((s) => s.scene);
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const tracks = useTracksStore((s) => s.tracks);
  const { takes, startTakePlayback, jumpToTakeAtOffset, playingTakeId, stopTakePlayback } = useTakesStore();
  const {
    sidesDrawerOpen, sidesZoomPct, sidesPopOut, showPdf, sidesPdf, sidesDoc,
    pinnedCues, autoFollowEnabled, autoFollowManualPaused, autoFollowDpcPaused,
    activeElementId, nextSpeakerLabel, toggleSidesDrawer, zoomSidesIn, zoomSidesOut,
    toggleSidesPopOut, toggleShowPdf, setSidesImportOpen, toggleAutoFollow,
    pauseAutoFollowFromScroll, resumeAutoFollow, pinScriptCue, removeScriptCue,
  } = useIntelligenceStore();

  const liveFollow = useLiveFollowStore();
  const manualScene = useIntelligenceStore((s) => s.sidesManualScene);
  const heardScene = useIntelligenceStore((s) => s.sidesHeardScene);
  const setManualScene = useIntelligenceStore((s) => s.setSidesManualScene);
  // A new slate scene takes the drawer back to following the slate.
  useEffect(() => setManualScene(null), [slateScene, setManualScene]);
  const [markupTool, setMarkupTool] = useState<MarkupTool>('read');
  const [strokesByScene, setStrokesByScene] = useState<Record<string, MarkupStroke[]>>(() => loadSidesMarkup<MarkupStroke>());
  const elementRefs = useRef<Record<string, HTMLDivElement | null>>({});

  const pdfView = showPdf && sidesPdf !== null;
  const [pdfInk, setPdfInk] = useState('');
  // Which sides PDF was seen to carry a call sheet, so a new one is not taken for the old.
  const [sheetIn, setSheetIn] = useState<Uint8Array | null>(null);
  const tellSheet = useCallback((has: boolean) => setSheetIn(has ? sidesPdf : null), [sidesPdf]);
  const attached = sidesPdf !== null && sheetIn === sidesPdf;
  const { callSheetPdf, callSheetOpen, setCallSheetOpen } = useIntelligenceStore();
  const sheetShown = callSheetOpen && (attached || callSheetPdf !== null);
  const [sheetInk, setSheetInk] = useState('');
  const [sheetZoom, setSheetZoom] = useState(100);
  const addStroke = useCallback((key: string, s: MarkupStroke) => setStrokesByScene((prev) => ({ ...prev, [key]: [...(prev[key] ?? []), s] })), []);
  const activeScene = resolveActiveScene(sidesDoc, manualScene, slateScene, heardScene);

  useEffect(() => { saveSidesMarkup(strokesByScene); }, [strokesByScene]);
  // The other window (SIDES pop-out, main window) draws on the same pages.
  useEffect(() => onSidesMarkup(() => setStrokesByScene(loadSidesMarkup<MarkupStroke>())), []);
  const sceneKey = sheetShown ? sheetInk : pdfView ? pdfInk : `${sidesDoc.title}::${activeScene?.sceneNumber ?? 'default'}`;
  const sceneStrokes = strokesByScene[sceneKey] ?? [];

  const latestSceneTake = useMemo(() => {
    const key = activeScene?.sceneNumber.toUpperCase();
    const matching = key
      ? takes.find((t) => !t.falseTake && t.scene.toUpperCase() === key)
      : undefined;
    return matching ?? takes.find((t) => !t.falseTake) ?? takes[0] ?? null;
  }, [activeScene, takes]);

  const following = (mode === 'full' || sidesDrawerOpen) && autoFollowEnabled && !autoFollowManualPaused && !autoFollowDpcPaused;
  const latestTakeLabel = latestSceneTake
    ? `${latestSceneTake.scene}_T${String(latestSceneTake.take).padStart(2, '0')}`
    : null;

  useEffect(() => {
    if (pdfView || !following || !activeElementId) return;
    const target = elementRefs.current[activeElementId];
    if (target && typeof target.scrollIntoView === 'function') {
      target.scrollIntoView({ behavior: 'smooth', block: 'center' });
    }
  }, [following, pdfView, activeElementId]);

  if (mode === 'drawer' && !sidesDrawerOpen) return null;

  const revClass = REV_COLORS[sidesDoc.revisionColor] ?? REV_COLORS.white;
  const shellClass =
    mode === 'full'
      ? 'flex-1 flex flex-col bg-bg-base min-h-0'
      : sidesPopOut
        ? 'fixed inset-4 z-40 flex flex-col bg-bg-base border-2 border-border-active shadow-2xl'
        : 'w-[390px] shrink-0 flex flex-col bg-bg-base border-l border-border-hard min-h-0';

  // Only a person's own scrolling pauses auto-follow: smooth programmatic scrolls and
  // layout shifts also fire `scroll`, so listen to the inputs instead.
  const handleUserScroll = () => pauseAutoFollowFromScroll();
  const handleScrollKey = (e: React.KeyboardEvent) => {
    if (['PageUp', 'PageDown', 'ArrowUp', 'ArrowDown', 'Home', 'End'].includes(e.key)) pauseAutoFollowFromScroll();
  };

  return (
    <aside aria-label="Production Sides Panel" className={shellClass}>
      <div className="flex items-center justify-between gap-1 px-2 py-1.5 bg-bg-panel border-b border-border-hard">
        <div className="flex items-center gap-1.5 min-w-0">
          <span className="font-mono text-xs font-bold uppercase text-text-primary truncate">SIDES</span>
          <span className={`px-1 py-0.5 border font-mono text-[9px] uppercase ${revClass}`}>
            {sidesDoc.revisionColor}
          </span>
          {sidesDoc.twoUpDetected && (
            <span className="px-1 py-0.5 border border-border-soft font-mono text-[9px] text-text-muted">2-UP</span>
          )}
        </div>
        <div className="flex items-center gap-1">
          <button
            type="button"
            disabled={isRecording || (!latestSceneTake && !playingTakeId)}
            onClick={() => {
              if (playingTakeId) stopTakePlayback();
              else if (latestSceneTake) startTakePlayback(latestSceneTake.id, isRecording);
            }}
            className="hw-key px-1.5 py-0.5 text-[10px] font-mono border-status-ok text-status-ok font-bold disabled:opacity-40"
            title={latestTakeLabel ? `Play latest take (${latestTakeLabel})` : 'No recorded takes yet'}
          >
            {playingTakeId ? '■ STOP LISTEN' : '▶ LISTEN LAST'}
          </button>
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
            onClick={() => {
              if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
                void cmdOpenPopoutWindow('popout-sides', 'Resonate Recorder — Production Sides', 'sides')
                  .then((opened) => { if (!opened) toggleSidesPopOut(); })
                  .catch(() => toggleSidesPopOut());
              } else {
                toggleSidesPopOut();
              }
            }}
            className={`hw-key px-1.5 py-0.5 text-[10px] font-mono ${
              sidesPopOut ? 'border-border-active text-border-active' : 'text-text-secondary'
            }`}
          >
            {sidesPopOut ? 'DOCK' : 'POP-OUT'}
          </button>
          {mode === 'drawer' && (
            <button
              type="button"
              onClick={toggleSidesDrawer}
              aria-label="Close Sides Drawer"
              className="hw-key px-1.5 py-0.5 text-[10px] font-mono text-text-muted"
            >
              ×
            </button>
          )}
        </div>
      </div>

      <SidesToolbar
        scenes={sidesDoc.scenes}
        activeSceneNumber={activeScene?.sceneNumber ?? ''}
        hasPdf={sidesPdf !== null}
        showPdf={pdfView}
        hasCallSheet={attached || callSheetPdf !== null}
        callSheetOpen={sheetShown}
        onToggleCallSheet={() => setCallSheetOpen(!sheetShown)}
        sidesZoomPct={sheetShown ? sheetZoom : sidesZoomPct}
        autoFollowEnabled={autoFollowEnabled}
        autoFollowManualPaused={autoFollowManualPaused}
        markupTool={markupTool}
        strokeCount={sceneStrokes.length}
        onSelectScene={setManualScene}
        onToggleShowPdf={toggleShowPdf}
        onZoomIn={sheetShown ? () => setSheetZoom((z) => Math.min(300, z + 25)) : zoomSidesIn}
        onZoomOut={sheetShown ? () => setSheetZoom((z) => Math.max(75, z - 25)) : zoomSidesOut}
        onToggleAutoFollow={autoFollowManualPaused ? resumeAutoFollow : toggleAutoFollow}
        onSetMarkupTool={setMarkupTool}
        onUndoStroke={() =>
          setStrokesByScene((prev) => ({ ...prev, [sceneKey]: (prev[sceneKey] ?? []).slice(0, -1) }))
        }
        onClearStrokes={() => setStrokesByScene((prev) => ({ ...prev, [sceneKey]: [] }))}
      />

      {(liveFollow.state === 'listening' || liveFollow.state === 'following' || liveFollow.message) && (
        <div className="px-2 py-0.5 bg-bg-panel border-b border-border-soft font-mono text-[9px] text-text-muted truncate" data-testid="live-follow-heard">
          {liveFollow.message ?? (liveFollow.heard ? `HEARD: ${liveFollow.heard.toLowerCase()}` : 'LISTENING TO MIX...')}
        </div>
      )}
      {nextSpeakerLabel && (
        <div className="px-2 py-1 bg-bg-panel border-b border-border-soft font-mono text-[10px] text-status-accent font-bold">
          {nextSpeakerLabel}
        </div>
      )}

      <div className="relative flex-1 flex flex-col min-h-0">
      {pdfView && sidesPdf ? (
        <PdfSidesView
          part="script"
          onCallSheet={tellSheet}
          bytes={sidesPdf}
          doc={sidesDoc}
          sceneNumber={activeScene?.sceneNumber ?? null}
          activeElementId={activeElementId}
          following={following}
          zoomPct={sidesZoomPct}
          tracks={tracks}
          cues={pinnedCues}
          tool={markupTool}
          strokes={strokesByScene}
          onAddStroke={addStroke}
          onPage={setPdfInk}
          onUserScroll={handleUserScroll}
          isRecording={isRecording}
          onJumpToTake={(takeId, offsetSec) => jumpToTakeAtOffset(takeId, offsetSec, isRecording)}
          onPinCue={pinScriptCue}
          onRemoveCue={removeScriptCue}
        />
      ) : (
        <div
          onWheel={handleUserScroll}
          onTouchMove={handleUserScroll}
          onKeyDown={handleScrollKey}
          className="flex-1 overflow-y-auto p-2.5 bg-[#E6E2D8]"
        >
          {activeScene ? (
            <div
              data-testid="digital-script-page"
              style={{ fontSize: `${(sidesZoomPct / 100) * 12}px` }}
              className="relative bg-[#FAF8F2] text-[#111111] border border-[#C8C2B4] shadow-sm p-3 flex flex-col gap-1.5 min-h-full"
            >
              <SidesMarkupCanvas
                tool={markupTool}
                penColor="#D32F2F"
                strokes={sceneStrokes}
                onAddStroke={(s) => addStroke(sceneKey, s)}
              />
              <div className="border-b-2 border-[#222222] pb-1 mb-1 font-mono text-[0.95em] font-bold uppercase tracking-wide text-[#111111]">
                SCENE {activeScene.sceneNumber} — {activeScene.heading}
              </div>
              {activeScene.elements.map((el) => (
                <div key={el.id} ref={(node) => { elementRefs.current[el.id] = node; }}>
                  <SidesElementView
                    sceneNumber={activeScene.sceneNumber}
                    element={el}
                    isActive={el.id === activeElementId}
                    isRecording={isRecording}
                    tracks={tracks}
                    cues={pinnedCues.filter((c) => c.elementId === el.id)}
                    latestSceneTakeId={latestSceneTake?.id ?? null}
                    latestSceneTakeLabel={latestTakeLabel}
                    onJumpToTake={(takeId, offsetSec) => jumpToTakeAtOffset(takeId, offsetSec, isRecording)}
                    onPlayTake={(takeId) => startTakePlayback(takeId, isRecording)}
                    onPinCue={pinScriptCue}
                    onRemoveCue={removeScriptCue}
                  />
                </div>
              ))}
            </div>
          ) : (
            <div className="text-xs font-mono text-[#555555] p-3">
              No sides loaded. Click IMPORT to load PDF / FDX / Fountain.
            </div>
          )}
        </div>
      )}
      {sheetShown && (
        <CallSheetView attached={attached} scene={activeScene} zoomPct={sheetZoom} tool={markupTool} strokes={strokesByScene} onAddStroke={addStroke} onPage={setSheetInk} />
      )}
      </div>
    </aside>
  );
}
