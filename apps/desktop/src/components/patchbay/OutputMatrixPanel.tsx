import { useEffect, useState } from 'react';
import { InUseOption } from '../common/InUseOption';
import { useOutputMatrixStore } from '../../stores/outputMatrixStore';

const OUT_CHANNELS = Array.from({ length: 16 }, (_, i) => i + 1);

/**
 * Hardware Output Bus Matrix (HP L/R, MIX L/R, IFB 1/2, THUMPER/CLICK, LTC OUT -> Physical Out 1..16).
 * Boots OFF for cart safety; provides a prominent 1-tap HW OUT enable button.
 */
export function OutputMatrixPanel() {
  const [hoverRow, setHoverRow] = useState<number | null>(null);
  const [hoverCol, setHoverCol] = useState<number | null>(null);
  const { matrix, devices, refresh, setEnabled, setBusRoute, patchOptions } =
    useOutputMatrixStore();

  useEffect(() => {
    void refresh();
  }, [refresh]);

  return (
    <div className="flex flex-col flex-1 min-h-0 gap-2">
      {/* Top Safe-Boot Hardware Output Control Strip */}
      <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 bg-bg-panel border border-border-hard">
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={() => void setEnabled(!matrix.enabled, matrix.selectedDeviceId)}
            className={`hw-key min-h-[38px] px-4 text-xs font-bold ${
              matrix.enabled
                ? 'bg-status-ok text-bg-base border-status-ok'
                : 'border-status-warn text-status-warn bg-bg-inset'
            }`}
            aria-label="Toggle Hardware Audio Outputs"
          >
            {matrix.enabled ? 'HW OUT: LIVE' : 'HW OUT: OFF (SAFE BOOT) — TURN ON'}
          </button>

          <select
            aria-label="Hardware Output Device"
            value={matrix.selectedDeviceId ?? devices[0]?.id ?? ''}
            onChange={(e) => {
              const id = e.target.value;
              if (matrix.enabled) {
                void setEnabled(true, id);
              } else {
                useOutputMatrixStore.setState((s) => ({
                  matrix: { ...s.matrix, selectedDeviceId: id },
                }));
              }
            }}
            className="bg-bg-inset border border-border-hard text-text-primary font-mono text-xs px-2 py-1.5 min-h-[36px] max-w-[280px]"
          >
            <InUseOption id={matrix.selectedDeviceId} listed={devices} />
            {devices.map((d) => (
              <option key={d.id} value={d.id}>
                {d.name} ({d.channels}ch · {d.sampleRate / 1000}k)
              </option>
            ))}
          </select>

          <span className="font-mono text-[11px] text-text-secondary">
            {matrix.statusMessage}
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            onClick={() => void patchOptions({ slateActive: !matrix.slateActive })}
            className={`hw-key min-h-[34px] px-3 text-[11px] font-bold ${
              matrix.slateActive
                ? 'bg-status-rec text-white border-status-rec'
                : 'text-text-secondary'
            }`}
            title="Talkback / Slate Mic — ducks IFB 1 & IFB 2 by -20 dB"
          >
            {matrix.slateActive ? 'SLATE ON (-20dB IFB)' : 'SLATE / TALKBACK'}
          </button>

          <button
            type="button"
            onClick={() => void patchOptions({ ltcOutEnabled: !matrix.ltcOutEnabled })}
            className={`hw-key min-h-[34px] px-3 text-[11px] font-bold ${
              matrix.ltcOutEnabled
                ? 'bg-status-accent text-bg-base border-status-accent'
                : 'text-text-secondary'
            }`}
            title="Generate SMPTE 12M LTC audio on LTC OUT bus"
          >
            {matrix.ltcOutEnabled ? 'LTC OUT: ON' : 'LTC OUT: OFF'}
          </button>

          <button
            type="button"
            onClick={() => void patchOptions({ thumperOutEnabled: !matrix.thumperOutEnabled })}
            className={`hw-key min-h-[34px] px-3 text-[11px] font-bold ${
              matrix.thumperOutEnabled
                ? 'bg-status-warn text-bg-base border-status-warn'
                : 'text-text-secondary'
            }`}
            title="Route 50 Hz Thumper / Earwig Click to THUMPER bus"
          >
            {matrix.thumperOutEnabled ? 'THUMPER: ON' : 'THUMPER: OFF'}
          </button>
        </div>
      </div>

      {/* Bus -> Physical Hardware Outputs 1..16 Crosspoint Table */}
      <div className="flex-1 min-h-0 overflow-auto border border-border-hard bg-bg-panel">
        <table className="w-full border-collapse font-mono text-xs">
          <thead className="sticky top-0 z-10 bg-bg-surface border-b border-border-hard">
            <tr>
              <th className="text-left px-3 py-2 text-text-secondary border-r border-border-hard min-w-[190px]">
                OUTPUT BUS / LEVEL
              </th>
              <th className="px-2 py-2 text-center text-text-muted border-r border-border-hard w-12">
                OFF
              </th>
              {OUT_CHANNELS.map((ch) => (
                <th
                  key={ch}
                  className={`px-1 py-2 text-center border-r border-border-hard/40 min-w-[44px] ${hoverCol === ch ? "bg-status-accent/25 text-status-accent font-bold" : "text-text-secondary"}`}
                >
                  OUT {ch}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {matrix.busRoutes.map((route) => {
              const peakDb = matrix.busPeaksDbfs[route.busIndex] ?? -96;
              const pct = Math.max(0, Math.min(100, ((peakDb + 60) / 60) * 100));
              const isHot = peakDb >= -6;
              return (
                <tr
                  key={route.busId}
                  className={`border-b border-border-hard/50 ${hoverRow === route.busIndex ? "bg-status-accent/10" : ""}`}
                >
                  <td className="px-3 py-2 border-r border-border-hard">
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-bold text-text-primary">{route.busLabel}</span>
                      <span className="text-[10px] text-text-muted tabular-nums">
                        {matrix.enabled ? `${peakDb.toFixed(0)} dB` : 'OFF'}
                      </span>
                    </div>
                    <div className="w-full h-1.5 bg-bg-inset mt-1 overflow-hidden">
                      <div
                        className={`h-full transition-all duration-100 ${
                          isHot ? 'bg-status-warn' : 'bg-status-ok'
                        }`}
                        style={{ width: `${matrix.enabled ? pct : 0}%` }}
                      />
                    </div>
                  </td>
                  <td className="p-1 text-center border-r border-border-hard">
                    <button
                      type="button"
                      onClick={() => void setBusRoute(route.busIndex, 0)}
                      className={`w-8 h-8 font-bold text-[10px] border ${
                        route.physicalChannel === 0
                          ? 'bg-status-warn/20 border-status-warn text-status-warn'
                          : 'border-border-hard/40 text-text-muted hover:text-text-primary'
                      }`}
                    >
                      —
                    </button>
                  </td>
                  {OUT_CHANNELS.map((ch) => {
                    const active = route.physicalChannel === ch;
                    const isTarget = hoverRow === route.busIndex && hoverCol === ch;
                    const crosshair = hoverRow === route.busIndex || hoverCol === ch;
                    return (
                      <td
                        key={ch}
                        onMouseEnter={() => { setHoverRow(route.busIndex); setHoverCol(ch); }}
                        onMouseLeave={() => { setHoverRow(null); setHoverCol(null); }}
                        className="p-0 text-center border-r border-border-hard/30"
                      >
                        <button
                          type="button"
                          aria-label={`Route ${route.busLabel} to Physical Output ${ch}`}
                          aria-pressed={active}
                          title={active ? `Click to unpatch ${route.busLabel} from OUT ${ch}` : undefined}
                          onClick={() => void setBusRoute(route.busIndex, active ? 0 : ch)}
                          className={`w-full h-[42px] font-bold text-xs flex items-center justify-center cursor-pointer ${
                            active
                              ? 'bg-status-accent text-text-inverse'
                              : isTarget
                                ? 'bg-status-accent/30 ring-2 ring-inset ring-status-accent text-status-accent'
                                : crosshair
                                  ? 'bg-status-accent/12 text-transparent'
                                  : 'bg-bg-base text-transparent'
                          }`}
                        >
                          {active ? '●' : isTarget ? '+' : ''}
                        </button>
                      </td>
                    );
                  })}
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </div>
  );
}
