import { useEffect } from 'react';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useLayoutStore } from '../../stores/layoutStore';
import { useTakesStore } from '../../stores/takesStore';
import { useTransportStore } from '../../stores/transportStore';

export function TakePlaybackBar() {
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const setReportModalOpen = useLayoutStore((s) => s.setReportModalOpen);
  const { transcripts, lastSrtExportMessage, exportTakeSrtLocal } = useIntelligenceStore();
  const {
    takes,
    playingTakeId,
    selectedTakeId,
    playheadSec,
    playbackSoloTrack,
    playbackStatus,
    startTakePlayback,
    stopTakePlayback,
    setPlayheadSec,
    seekTakePlayback,
    setPlaybackSoloTrack,
  } = useTakesStore();

  const active =
    takes.find((t) => t.id === (playingTakeId ?? selectedTakeId)) ?? takes[0] ?? null;
  const hasTranscript = active ? transcripts.some((t) => t.takeId === active.id) : false;

  useEffect(() => {
    if (!playingTakeId || isRecording) return;
    const playingTake = takes.find((t) => t.id === playingTakeId);
    const maxDur = playingTake ? Math.max(0.5, playingTake.durationSecs) : 60;
    const timer = window.setInterval(() => {
      const cur = useTakesStore.getState().playheadSec;
      const next = cur + 0.1;
      if (next >= maxDur) {
        stopTakePlayback();
      } else {
        setPlayheadSec(next);
      }
    }, 100);
    return () => window.clearInterval(timer);
  }, [playingTakeId, isRecording, takes, setPlayheadSec, stopTakePlayback]);

  return (
    <div className="flex flex-wrap items-center justify-between gap-2 px-2 py-1 bg-bg-inset border-t border-border-hard">
      <div className="flex items-center gap-2 flex-1 min-w-[260px]">
        <button
          type="button"
          disabled={isRecording || !active}
          onClick={() => {
            if (!active) return;
            if (playingTakeId) stopTakePlayback();
            else startTakePlayback(active.id, isRecording);
          }}
          className={`hw-key min-h-[30px] px-2.5 text-[11px] font-mono ${
            playingTakeId ? 'border-status-ok text-status-ok' : ''
          }`}
        >
          {playingTakeId ? '■ STOP REVIEW' : '▶ REVIEW TAKE'}
        </button>

        {active && (
          <>
            <span className="font-mono text-[11px] text-text-primary tabular-nums">
              {active.scene}_T{String(active.take).padStart(2, '0')}
            </span>
            <input
              type="range"
              min={0}
              max={Math.max(1, active.durationSecs)}
              step={0.1}
              value={playheadSec}
              disabled={isRecording}
              onChange={(e) => seekTakePlayback(Number(e.target.value))}
              aria-label="Take Review Scrub"
              className="flex-1 max-w-[220px] accent-status-ok"
            />
            <span className="font-mono text-[10px] text-text-secondary tabular-nums">
              {playheadSec.toFixed(1)}s / {active.durationSecs.toFixed(0)}s
            </span>
            <select
              value={playbackSoloTrack === null ? 'mix' : String(playbackSoloTrack)}
              onChange={(e) =>
                setPlaybackSoloTrack(e.target.value === 'mix' ? null : Number(e.target.value))
              }
              aria-label="Playback Track Solo"
              className="bg-bg-panel border border-border-soft px-1.5 py-0.5 font-mono text-[10px] text-text-primary"
            >
              <option value="mix">MIX L/R</option>
              {active.trackNames.map((n, idx) => (
                <option key={n} value={String(idx)}>
                  ISO: {n}
                </option>
              ))}
            </select>
            {playbackStatus && (
              <span className="font-mono text-[10px] text-status-ok truncate max-w-[180px]">
                {playbackStatus}
              </span>
            )}
          </>
        )}
      </div>

      <div className="flex items-center gap-1.5">
        {lastSrtExportMessage && (
          <span className="font-mono text-[10px] text-status-ok">{lastSrtExportMessage}</span>
        )}
        <button
          type="button"
          disabled={!active || !hasTranscript}
          onClick={() => {
            if (active) exportTakeSrtLocal(active.id);
          }}
          className="hw-key min-h-[30px] px-2 text-[10px] font-mono text-text-secondary"
          title="Export offline Whisper transcript (.srt + .txt)"
        >
          EXPORT .SRT
        </button>
        <button
          type="button"
          onClick={() => setReportModalOpen(true)}
          className="hw-key min-h-[30px] px-3 text-[11px] font-mono border-status-accent text-status-accent"
        >
          EXPORT SOUND REPORT (PDF / CSV / ALE)
        </button>
      </div>
    </div>
  );
}
