import { useEffect, useMemo, useRef, useState } from 'react';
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
 * (`SIDES_INTEGRATION.md`, Q51–Q54). Auto-follows active Scene and active dialogue line.
 */
export function SidesDrawer() {
  const slateScene = useSlateStore((s) => s.scene);
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const tracks = useTracksStore((s) => s.tracks);
  const { takes, startTakePlayback, jumpToTakeAtOffset } = useTakesStore();
  const {
    sidesDrawerOpen,
    sidesPopOut,
    rawPdfFallback,
    rawPdfUrl,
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
  const elementRefs = useRef<Record<string, HTMLDivElement | null>>({});
  const programmaticScrollUntilRef = useRef<number>(0);

  const autoMatched = sidesDoc.scenes.find(
    (sc) => sc.sceneNumber.toUpperCase() === slateScene.toUpperCase(),
  );
  const activeScene =
    (manualScene ? sidesDoc.scenes.find((sc) => sc.sceneNumber === manualScene) : undefined) ??
    autoMatched ??
    sidesDoc.scenes[0] ??
    null;

  const latestSceneTake = useMemo(() => {
    const sceneKey = activeScene?.sceneNumber.toUpperCase();
    const matching = sceneKey
      ? takes.find((t) => !t.falseTake && t.scene.toUpperCase() === sceneKey)
      : undefined;
    return matching ?? takes.find((t) => !t.falseTake) ?? takes[0] ?? null;
  }, [activeScene, takes]);

  const latestTakeLabel = latestSceneTake
    ? `${latestSceneTake.scene}_T${String(latestSceneTake.take).padStart(2, '0')}`
    : null;

  useEffect(() => {
    const active = sidesDrawerOpen && !rawPdfFallback && autoFollowEnabled && !autoFollowManualPaused && !autoFollowDpcPaused;
    if (!active || !activeElementId) return;
    const target = elementRefs.current[activeElementId];
    if (target && typeof target.scrollIntoView === 'function') {
      programmaticScrollUntilRef.current = Date.now() + 600;
      target.scrollIntoView({ behavior: 'smooth', block: 'center' });
    }
  }, [sidesDrawerOpen, rawPdfFallback, autoFollowEnabled, autoFollowManualPaused, autoFollowDpcPaused, activeElementId]);

  if (!sidesDrawerOpen) return null;

  const revClass = REV_COLORS[sidesDoc.revisionColor] ?? REV_COLORS.white;
  const shellClass = sidesPopOut
    ? 'fixed inset-4 z-40 flex flex-col bg-bg-base border-2 border-border-active shadow-2xl'
    : 'w-[360px] shrink-0 flex flex-col bg-bg-base border-l border-border-hard min-h-0';

  const handleListScroll = () => {
    if (Date.now() < programmaticScrollUntilRef.current) return;
    pauseAutoFollowFromScroll();
  };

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
            disabled={isRecording || !latestSceneTake}
            onClick={() => {
              if (latestSceneTake) startTakePlayback(latestSceneTake.id, isRecording);
            }}
            className="hw-key px-1.5 py-0.5 text-[10px] font-mono border-status-ok text-status-ok font-bold disabled:opacity-40"
            title={latestTakeLabel ? `Play latest take (${latestTakeLabel})` : 'No recorded takes yet'}
          >
            ▶ LISTEN LAST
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

      <div className="flex flex-wrap items-center justify-between gap-1 px-2 py-1.5 bg-bg-inset border-b border-border-hard font-mono text-[10px]">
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
            className={`hw-key px-2 py-0.5 text-[10px] font-bold ${
              autoFollowDpcPaused
                ? 'border-status-warn text-status-warn bg-bg-panel'
                : autoFollowEnabled && !autoFollowManualPaused
                  ? 'border-status-ok text-status-ok bg-bg-panel'
                  : 'border-border-active text-border-active'
            }`}
            title="Live auto-follow scroll (pauses on manual scroll or DPC > 1ms)"
          >
            {autoFollowDpcPaused
              ? 'AUTO: DPC PAUSED'
              : autoFollowManualPaused
                ? 'RESUME AUTO-FOLLOW'
                : autoFollowEnabled
                  ? 'AUTO-FOLLOW ON'
                  : 'AUTO-FOLLOW'}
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
        rawPdfUrl ? (
          <div className="flex-1 flex flex-col min-h-0 bg-bg-inset">
            <div className="px-2 py-1 bg-bg-panel border-b border-border-soft font-mono text-[10px] text-status-warn font-bold">
              RAW PDF VIEW — {sidesDoc.title}
            </div>
            <iframe
              src={rawPdfUrl}
              title={`Raw PDF Sides - ${sidesDoc.title}`}
              className="flex-1 w-full border-0 bg-white"
            />
          </div>
        ) : (
          <div className="flex-1 p-3 overflow-y-auto font-mono text-xs text-text-secondary bg-bg-inset">
            <div className="border border-border-hard bg-bg-panel p-3 space-y-2">
              <div className="text-[10px] uppercase text-status-warn font-bold">
                RAW PDF FALLBACK VIEW — {sidesDoc.title}
              </div>
              <p className="text-[11px] text-text-muted">
                Original unmodified page preview ({sidesDoc.watermarksStripped} watermarks detected
                in clean mode). Click IMPORT to load a .PDF file for live embedded viewing, or
                toggle CLEAN TEXT to return to color-coded interactive sides.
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
        )
      ) : (
        <div
          onScroll={handleListScroll}
          className="flex-1 overflow-y-auto p-2 flex flex-col gap-1.5 min-h-0"
        >
          {activeScene ? (
            <>
              <div className="font-mono text-[11px] font-bold uppercase text-text-primary border-b border-border-hard pb-1">
                SCENE {activeScene.sceneNumber} — {activeScene.heading}
              </div>
              {activeScene.elements.map((el) => (
                <div
                  key={el.id}
                  ref={(node) => {
                    elementRefs.current[el.id] = node;
                  }}
                >
                  <SidesElementView
                    sceneNumber={activeScene.sceneNumber}
                    element={el}
                    tracks={tracks}
                    cues={pinnedCues.filter((c) => c.elementId === el.id)}
                    isActive={activeElementId === el.id}
                    isRecording={isRecording}
                    latestSceneTakeId={latestSceneTake?.id ?? null}
                    latestSceneTakeLabel={latestTakeLabel}
                    onPinCue={(sc, elId, txt) => pinScriptCue(sc, elId, txt)}
                    onRemoveCue={removeScriptCue}
                    onJumpToTake={(takeId, sec) => jumpToTakeAtOffset(takeId, sec, isRecording)}
                  />
                </div>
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
