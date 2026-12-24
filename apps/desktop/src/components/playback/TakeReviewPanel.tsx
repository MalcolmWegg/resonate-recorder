import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useTakesStore } from '../../stores/takesStore';
import { useTransportStore } from '../../stores/transportStore';
import { TakeWaveformScrubber } from '../takes/TakeWaveformScrubber';
import { formatDur } from './cueFiles';
import { TranscriptPane } from './TranscriptPane';

const label = (t: { scene: string; take: number }) => `${t.scene}_T${String(t.take).padStart(2, '0')}`;

/** Listen back to the latest takes: what was said above, the waveform below. */
export function TakeReviewPanel() {
  const recording = useTransportStore((s) => s.transport === 'recording');
  const transcripts = useIntelligenceStore((s) => s.transcripts);
  const {
    takes,
    playingTakeId,
    selectedTakeId,
    playheadSec,
    playbackSoloTrack,
    playbackStatus,
    selectTake,
    jumpToTakeAtOffset,
    stopTakePlayback,
    seekTakePlayback,
    setPlayheadSec,
    setPlaybackSoloTrack,
  } = useTakesStore();
  // Newest first, as the take list is.
  const take = takes.find((t) => t.id === (playingTakeId ?? selectedTakeId)) ?? takes[0] ?? null;

  if (!take) {
    return (
      <section aria-label="Take Review Player" className="flex flex-1 items-center justify-center font-mono text-xs text-text-muted">
        NO TAKES YET. RECORD ONE AND IT SHOWS UP HERE.
      </section>
    );
  }
  const playing = playingTakeId === take.id;
  const jump = (sec: number) => void jumpToTakeAtOffset(take.id, sec, recording);
  const choose = (id: string) => {
    if (id === take.id) return;
    if (playingTakeId) stopTakePlayback();
    setPlayheadSec(0);
    setPlaybackSoloTrack(null);
    selectTake(id);
  };
  const stop = () => {
    // Stay where it was, so PLAY goes on from there.
    stopTakePlayback();
    setPlayheadSec(playheadSec);
  };
  const names = take.trackNames.length
    ? take.trackNames
    : Array.from({ length: take.trackCount }, (_, i) => `CH ${i + 1}`);

  return (
    <section aria-label="Take Review Player" className="flex flex-1 min-h-0 gap-2 p-2 bg-bg-base">
      <div aria-label="Latest Takes" className="w-[230px] shrink-0 flex flex-col gap-1 overflow-y-auto bg-bg-panel border border-border-hard p-1.5">
        {takes.map((t) => (
          <button
            key={t.id}
            type="button"
            aria-pressed={t.id === take.id}
            onClick={() => choose(t.id)}
            className={`flex items-center justify-between gap-2 px-2 min-h-[42px] shrink-0 border font-mono text-left ${
              t.id === take.id
                ? 'bg-bg-raised border-border-active text-text-primary'
                : 'bg-bg-inset border-border-soft text-text-secondary'
            }`}
          >
            <span className="min-w-0">
              <span className="block truncate text-[13px] font-bold">
                {t.circled ? '★ ' : ''}
                {label(t)}
                {t.falseTake ? ' (FALSE)' : ''}
              </span>
              <span className="block truncate text-[10px] text-text-muted tabular-nums">{t.tcStart}</span>
            </span>
            <span className="shrink-0 text-right text-[11px] tabular-nums">
              {formatDur(t.durationSecs)}
              {transcripts.some((x) => x.takeId === t.id) && (
                <span className="block text-[10px] text-status-accent">TEXT</span>
              )}
            </span>
          </button>
        ))}
      </div>

      <div className="flex flex-1 min-w-0 flex-col gap-2">
        <div className="flex flex-wrap items-center gap-2 bg-bg-panel border border-border-hard p-2 font-mono">
          <button
            type="button"
            disabled={recording}
            onClick={() => (playing ? stop() : jump(playheadSec >= take.durationSecs - 0.2 ? 0 : playheadSec))}
            className={`hw-key min-w-[116px] min-h-[42px] px-3 text-xs ${playing ? 'bg-status-ok text-text-inverse border-status-ok' : ''}`}
          >
            {playing ? '■ STOP' : '▶ PLAY TAKE'}
          </button>
          <button
            type="button"
            disabled={recording}
            onClick={() => (playing ? jump(Math.max(0, playheadSec - 5)) : seekTakePlayback(Math.max(0, playheadSec - 5)))}
            className="hw-key min-h-[42px] px-3 text-xs"
          >
            BACK 5 S
          </button>
          <span className="text-base font-bold text-text-primary">{label(take)}</span>
          <span className="text-xs text-text-secondary tabular-nums">
            {formatDur(playheadSec)} / {formatDur(take.durationSecs)}
          </span>
          <select
            value={playbackSoloTrack === null ? 'mix' : String(playbackSoloTrack)}
            onChange={(e) => setPlaybackSoloTrack(e.target.value === 'mix' ? null : Number(e.target.value))}
            aria-label="Listen to"
            className="ml-auto bg-bg-inset border border-border-soft px-2 min-h-[42px] text-xs text-text-primary"
          >
            <option value="mix">MIX L/R</option>
            {names.map((n, i) => (
              <option key={`${i}-${n}`} value={String(i)}>
                ISO: {n}
              </option>
            ))}
          </select>
          {(recording || playbackStatus) && (
            <span role="status" className="w-full text-[11px] text-text-secondary truncate">
              {recording ? 'Playback is off while you record.' : playbackStatus}
            </span>
          )}
        </div>

        <div className="flex-1 min-h-[90px] overflow-y-auto bg-bg-panel border border-border-hard p-2.5">
          <TranscriptPane take={take} playheadSec={playheadSec} playing={playing} disabled={recording} onJump={jump} />
        </div>

        <TakeWaveformScrubber
          key={take.id}
          takeId={take.id}
          filePath={take.filePath}
          durationSecs={take.durationSecs}
          playheadSec={playheadSec}
          disabled={recording}
          onSeek={seekTakePlayback}
          large
        />
      </div>
    </section>
  );
}
