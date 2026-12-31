import type { TrackInfo } from '../../ipc/types';
import { useTracksStore } from '../../stores/tracksStore';
import { CanvasMeter } from './CanvasMeter';

/** Up to 64 narrow standing meters in rows, all on one screen. The number arms the track. */
export function MeterWall({ tracks, locked }: { tracks: TrackInfo[]; locked: boolean }) {
  const toggleArm = useTracksStore((s) => s.toggleArm);
  return (
    <div aria-label="All Meters" className="flex-1 min-h-0 overflow-y-auto flex flex-wrap content-start gap-x-0.5 gap-y-1 p-1">
      {tracks.map((t) => (
        <div
          key={t.index}
          title={`${t.number} ${t.name}`}
          className={`flex flex-col items-center gap-0.5 w-[35px] bg-bg-panel border border-border-soft p-0.5 ${t.armed ? '' : 'opacity-55'}`}
        >
          <button
            type="button"
            disabled={locked || t.ltcChannel}
            aria-label={`Arm track ${t.number}`}
            aria-pressed={t.armed}
            onClick={(e) => toggleArm(t.index, locked, e.shiftKey)}
            className={`hw-key w-full py-0.5 text-[10px] font-mono font-bold ${t.armed ? 'bg-status-rec text-white border-status-rec' : 'text-text-secondary'}`}
          >
            {String(t.number).padStart(2, '0')}
          </button>
          <CanvasMeter channelIndex={t.index} orientation="vertical" armed={t.armed} />
          <span className="font-mono text-[8px] leading-tight text-text-primary w-full text-center overflow-hidden whitespace-nowrap">{t.name}</span>
        </div>
      ))}
    </div>
  );
}
