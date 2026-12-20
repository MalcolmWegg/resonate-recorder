import { useEffect } from 'react';
import { useMonitorStore } from '../../stores/monitorStore';
import { useOutputMatrixStore } from '../../stores/outputMatrixStore';
import { useTracksStore } from '../../stores/tracksStore';
import { MixerFaderStrip } from './MixerFaderStrip';

/**
 * Dedicated Cart Mixer Fader View:
 * - Vertical fader bank ordered by user display order (BWF channel numbers stay fixed for post)
 * - Right-pinned Master Mix L/R + HP Monitor + Safe-Boot HW OUT control section
 */
export function MixerView() {
  const { tracks, displayOrder } = useTracksStore();
  const { matrix, refresh, setEnabled, patchOptions } = useOutputMatrixStore();
  const { dim, levelPct, toggleDim, setLevelPct } = useMonitorStore();

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const orderedTracks = displayOrder
    .map((idx) => tracks[idx])
    .filter((t): t is NonNullable<typeof t> => Boolean(t) && !t.hidden && !t.ltcChannel);

  return (
    <section
      aria-label="Cart Mixer Fader View"
      className="flex flex-col flex-1 min-h-0 p-2 bg-bg-base gap-2"
    >
      {/* Top Mixer Control Bar */}
      <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-1.5 bg-bg-panel border border-border-hard">
        <div className="flex flex-wrap items-center gap-2">
          <span className="font-mono text-xs font-bold uppercase text-border-active">
            LIVE CART MIXER — {orderedTracks.length} ACTIVE STRIPS
          </span>
          <span className="font-mono text-[10px] text-text-muted">
            (Display order independent of BWF poly channel order)
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            onClick={() => void setEnabled(!matrix.enabled, matrix.selectedDeviceId)}
            className={`hw-key min-h-[32px] px-3 text-[11px] font-bold ${
              matrix.enabled
                ? 'bg-status-ok text-bg-base border-status-ok'
                : 'border-status-warn text-status-warn bg-bg-inset'
            }`}
          >
            {matrix.enabled ? 'HW OUT: LIVE' : 'HW OUT: OFF — TURN ON'}
          </button>

          <button
            type="button"
            onClick={() => void patchOptions({ slateActive: !matrix.slateActive })}
            className={`hw-key min-h-[32px] px-3 text-[11px] font-bold ${
              matrix.slateActive
                ? 'bg-status-rec text-white border-status-rec'
                : 'text-text-secondary'
            }`}
          >
            {matrix.slateActive ? 'SLATE ON (-20dB IFB)' : 'SLATE / TALKBACK'}
          </button>

          <button
            type="button"
            onClick={() => void patchOptions({ ltcOutEnabled: !matrix.ltcOutEnabled })}
            className={`hw-key min-h-[32px] px-3 text-[11px] font-bold ${
              matrix.ltcOutEnabled
                ? 'bg-status-accent text-bg-base border-status-accent'
                : 'text-text-secondary'
            }`}
          >
            {matrix.ltcOutEnabled ? 'LTC OUT: ON' : 'LTC OUT: OFF'}
          </button>
        </div>
      </div>

      {/* Main Mixer Body: Scrollable Channel Strips + Right Pinned Master Section */}
      <div className="flex flex-1 min-h-0 gap-2 overflow-hidden">
        <div className="flex-1 min-w-0 flex gap-1.5 overflow-x-auto pb-1">
          {orderedTracks.map((track) => (
            <MixerFaderStrip key={track.index} track={track} />
          ))}
        </div>

        {/* Right Pinned Master Mix L/R & HP Monitor Section */}
        <aside
          aria-label="Master Mix and Headphone Monitor"
          className="w-[210px] shrink-0 bg-bg-panel border border-border-hard p-2.5 flex flex-col gap-2.5 font-mono"
        >
          <div className="border-b border-border-hard pb-1.5">
            <div className="text-xs font-bold text-status-rec uppercase">MASTER MIX L/R</div>
            <div className="text-[10px] text-text-muted mt-0.5 truncate">
              {matrix.selectedDeviceName}
            </div>
          </div>

          {/* Master Mix Fader */}
          <div className="flex-1 min-h-[150px] flex items-center justify-center gap-3 bg-bg-inset/50 border border-border-hard/60 py-2">
            <div className="w-8 flex items-center justify-center">
              <input
                type="range"
                aria-label="Master Mix L/R Fader"
                min={-60}
                max={12}
                step={0.5}
                value={matrix.masterMixDb}
                onDoubleClick={() => void patchOptions({ masterMixDb: 0 })}
                onChange={(e) =>
                  void patchOptions({ masterMixDb: Number(e.target.value) })
                }
                className="w-[140px] -rotate-90 accent-status-rec cursor-pointer"
              />
            </div>
            <div className="flex flex-col gap-1 text-[10px] text-text-secondary">
              <span className="font-bold text-text-primary text-xs tabular-nums">
                {matrix.masterMixDb > 0 ? '+' : ''}
                {matrix.masterMixDb.toFixed(1)} dB
              </span>
              <span>MIX L: {(matrix.busPeaksDbfs[2] ?? -96).toFixed(0)} dB</span>
              <span>MIX R: {(matrix.busPeaksDbfs[3] ?? -96).toFixed(0)} dB</span>
              <span>IFB 1: {(matrix.busPeaksDbfs[4] ?? -96).toFixed(0)} dB</span>
              <span>IFB 2: {(matrix.busPeaksDbfs[5] ?? -96).toFixed(0)} dB</span>
            </div>
          </div>

          {/* Headphone Monitor Controls */}
          <div className="flex flex-col gap-1.5 border-t border-border-hard pt-2">
            <div className="flex items-center justify-between text-[10px]">
              <span className="font-bold text-text-primary">HP MONITOR</span>
              <span className="tabular-nums text-border-active">{levelPct}%</span>
            </div>
            <input
              type="range"
              aria-label="Headphone Monitor Level"
              min={0}
              max={100}
              value={levelPct}
              onChange={(e) => setLevelPct(Number(e.target.value))}
              className="w-full accent-border-active cursor-pointer"
            />
            <button
              type="button"
              onClick={toggleDim}
              className={`hw-key min-h-[32px] text-[11px] font-bold ${
                dim ? 'bg-status-warn text-bg-base border-status-warn' : 'text-text-secondary'
              }`}
            >
              {dim ? 'DIM ACTIVE (-20 dB)' : 'DIM (-20 dB)'}
            </button>
          </div>
        </aside>
      </div>
    </section>
  );
}
