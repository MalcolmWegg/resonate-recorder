import { useEffect, useState } from 'react';
import { useOutputMatrixStore } from '../../stores/outputMatrixStore';
import { useTracksStore } from '../../stores/tracksStore';
import { HwOutKeys } from '../common/HwOutKeys';
import { SyncBeepKey } from '../common/SyncBeepKey';
import { TalkKey } from '../common/TalkKey';
import { MasterBusSection } from './MasterBusSection';
import { MixerFaderStrip } from './MixerFaderStrip';
import { stripKind } from './stripKind';

type StripFilter = 'all' | 'armed' | 'mix_boom' | 'lavs';

/**
 * Dedicated Cart Mixer Fader View:
 * - Pro calibrated console fader bank ordered by user display order
 * - Strip bank filter pills (ALL / ARMED / MIX+BOOM / LAVS)
 * - Right-pinned Master Mix L/R + IFB 1/2 Bus Meters + HP Monitor
 */
export function MixerView() {
  const [filter, setFilter] = useState<StripFilter>('all');
  const { tracks, displayOrder, clearAllSolos } = useTracksStore();
  const refresh = useOutputMatrixStore((s) => s.refresh);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const activeTracks = displayOrder
    .map((idx) => tracks[idx])
    .filter((t): t is NonNullable<typeof t> => Boolean(t) && !t.hidden && !t.ltcChannel);

  const visibleTracks = activeTracks.filter((t) => {
    if (filter === 'armed') return t.armed;
    return filter === 'all' || stripKind(t) === filter;
  });

  return (
    <section
      aria-label="Cart Mixer Fader View"
      className="flex flex-col flex-1 min-h-0 p-2 bg-bg-base gap-2"
    >
      <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-1.5 bg-bg-panel border border-border-hard">
        <div className="flex flex-wrap items-center gap-2">
          <span className="font-mono text-xs font-bold uppercase text-border-active">
            LIVE CART MIXER — {visibleTracks.length}/{activeTracks.length} STRIPS
          </span>

          <div className="flex items-center gap-1 ml-1">
            {(
              [
                ['all', 'ALL'],
                ['armed', 'ARMED'],
                ['mix_boom', 'MIX/BOOM'],
                ['lavs', 'LAVS'],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                onClick={() => setFilter(id)}
                className={`hw-key min-h-[26px] px-2 text-[10px] font-mono ${
                  filter === id ? 'border-border-active text-border-active' : 'text-text-muted'
                }`}
              >
                {label}
              </button>
            ))}
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            onClick={clearAllSolos}
            className="hw-key min-h-[44px] px-2 text-[10px] font-mono text-text-secondary"
          >
            CLR SOLOS
          </button>

          <HwOutKeys />
          <TalkKey talk="slate" />
          <TalkKey talk="private_line" />
          <SyncBeepKey />
        </div>
      </div>

      <div className="flex flex-1 min-h-0 gap-2 overflow-hidden">
        <div className="flex-1 min-w-0 flex gap-1.5 overflow-x-auto pb-1">
          {visibleTracks.map((track) => (
            <MixerFaderStrip key={track.index} track={track} />
          ))}
        </div>

        <MasterBusSection />
      </div>
    </section>
  );
}
