import { useEffect, useRef } from 'react';
import { broadcastScaleNorm, subscribeMeterFrames } from '../../ipc/meterBus';
import { useMonitorStore } from '../../stores/monitorStore';
import { useOutputMatrixStore } from '../../stores/outputMatrixStore';
import { ConsoleFader } from './ConsoleFader';

/**
 * Right-Pinned Master Mix L/R, IFB 1/2 Bus Meters & Headphone Monitor Section.
 */
export function MasterBusSection() {
  const { matrix, patchOptions } = useOutputMatrixStore();
  const { dim, levelPct, source, setSource, toggleDim, setLevelPct } = useMonitorStore();

  const mixLRef = useRef<HTMLDivElement | null>(null);
  const mixRRef = useRef<HTMLDivElement | null>(null);
  const ifb1Ref = useRef<HTMLDivElement | null>(null);
  const ifb2Ref = useRef<HTMLDivElement | null>(null);
  const mixLDbRef = useRef<HTMLSpanElement | null>(null);
  const mixRDbRef = useRef<HTMLSpanElement | null>(null);
  const ifb1DbRef = useRef<HTMLSpanElement | null>(null);
  const ifb2DbRef = useRef<HTMLSpanElement | null>(null);

  useEffect(() => {
    let last = 0;
    return subscribeMeterFrames((frame) => {
      const now = performance.now();
      if (now - last < 33) return;
      last = now;
      const gainOffset = matrix.masterMixDb;
      const rawL = matrix.enabled ? (matrix.busPeaksDbfs[2] ?? -96) : (frame.peaksDbfs[0] ?? -96);
      const rawR = matrix.enabled ? (matrix.busPeaksDbfs[3] ?? -96) : (frame.peaksDbfs[1] ?? -96);
      const mixL = Math.min(0, rawL + gainOffset);
      const mixR = Math.min(0, rawR + gainOffset);
      const ifb1 = matrix.enabled ? (matrix.busPeaksDbfs[4] ?? -96) : Math.max(rawL, rawR) - 2;
      const ifb2 = matrix.enabled
        ? (matrix.busPeaksDbfs[5] ?? -96)
        : Math.max(frame.peaksDbfs[2] ?? -96, frame.peaksDbfs[3] ?? -96);

      const paintVert = (el: HTMLDivElement | null, db: number) => {
        if (!el) return;
        el.style.height = `${broadcastScaleNorm(db) * 100}%`;
        el.style.backgroundColor =
          db >= -2 ? 'var(--color-rec)' : db >= -12 ? 'var(--color-warn)' : 'var(--color-ok)';
      };
      const paintHoriz = (el: HTMLDivElement | null, db: number) => {
        if (!el) return;
        el.style.width = `${broadcastScaleNorm(db) * 100}%`;
        el.style.backgroundColor =
          db >= -2 ? 'var(--color-rec)' : db >= -12 ? 'var(--color-warn)' : '#38BDF8';
      };

      paintVert(mixLRef.current, mixL);
      paintVert(mixRRef.current, mixR);
      paintHoriz(ifb1Ref.current, ifb1);
      paintHoriz(ifb2Ref.current, ifb2);

      const fmt = (db: number) => (db <= -72 ? '-∞' : `${db.toFixed(0)}`);
      if (mixLDbRef.current) mixLDbRef.current.textContent = fmt(mixL);
      if (mixRDbRef.current) mixRDbRef.current.textContent = fmt(mixR);
      if (ifb1DbRef.current) ifb1DbRef.current.textContent = `${fmt(ifb1)} dB`;
      if (ifb2DbRef.current) ifb2DbRef.current.textContent = `${fmt(ifb2)} dB`;
    });
  }, [matrix.enabled, matrix.masterMixDb, matrix.busPeaksDbfs]);

  const monSources: ReadonlyArray<{ id: 'MIX_LR' | 'SOLO' | 'PFL' | 'PLAYBACK'; label: string }> = [
    { id: 'MIX_LR', label: 'MIX' },
    { id: 'SOLO', label: 'SOLO' },
    { id: 'PFL', label: 'PFL' },
    { id: 'PLAYBACK', label: 'PLAY' },
  ];

  return (
    <aside
      aria-label="Master Mix and Headphone Monitor"
      className="w-[235px] shrink-0 bg-bg-panel border border-border-hard p-2.5 flex flex-col gap-2 font-mono"
    >
      <div className="border-b border-border-hard pb-1.5 flex items-center justify-between">
        <div className="min-w-0">
          <div className="text-xs font-bold text-status-rec uppercase">MASTER MIX L/R</div>
          <div className="text-[10px] text-text-muted truncate" title={matrix.selectedDeviceName}>
            {matrix.selectedDeviceName}
          </div>
        </div>
        <span className="text-xs font-bold tabular-nums text-text-primary bg-bg-inset border border-border-hard px-1.5 py-0.5">
          {matrix.masterMixDb > 0 ? '+' : ''}
          {matrix.masterMixDb.toFixed(1)} dB
        </span>
      </div>

      <div className="flex-1 min-h-[180px] flex items-stretch justify-center gap-3 bg-[#0B0D13] border border-border-hard/70 p-2.5">
        <ConsoleFader
          valueDb={matrix.masterMixDb}
          onChange={(db) => void patchOptions({ masterMixDb: db })}
          ariaLabel="Master Mix L/R Fader"
          accent="red"
          showScale
        />

        <div className="flex flex-col items-center gap-1">
          <div className="flex items-stretch gap-1.5 flex-1">
            {[
              { ref: mixLRef, label: 'L' },
              { ref: mixRRef, label: 'R' },
            ].map((ch) => (
              <div key={ch.label} className="flex flex-col items-center gap-1">
                <div className="relative w-3.5 flex-1 bg-bg-inset border border-border-hard/80 overflow-hidden">
                  <div
                    ref={ch.ref}
                    className="absolute bottom-0 left-0 right-0"
                    style={{ height: '0%' }}
                  />
                  <div
                    style={{ bottom: `${broadcastScaleNorm(-20) * 100}%` }}
                    className="absolute left-0 right-0 h-[1px] bg-white/50 pointer-events-none"
                  />
                </div>
                <span className="text-[9px] text-text-muted">{ch.label}</span>
              </div>
            ))}
          </div>
          <div className="flex gap-1.5 text-[9px] tabular-nums text-text-secondary">
            <span ref={mixLDbRef}>-∞</span>
            <span className="text-text-muted">/</span>
            <span ref={mixRDbRef}>-∞</span>
          </div>
        </div>
      </div>

      <div className="flex flex-col gap-1.5 border-t border-border-hard pt-2">
        {[
          { label: 'IFB 1 (DIR)', barRef: ifb1Ref, dbRef: ifb1DbRef },
          { label: 'IFB 2 (BOOM)', barRef: ifb2Ref, dbRef: ifb2DbRef },
        ].map((bus) => (
          <div key={bus.label} className="flex flex-col gap-0.5">
            <div className="flex items-center justify-between text-[9px]">
              <span className="text-text-secondary font-bold">{bus.label}</span>
              <span ref={bus.dbRef} className="tabular-nums text-text-muted">
                -∞ dB
              </span>
            </div>
            <div className="h-2 bg-bg-inset border border-border-hard/70 overflow-hidden">
              <div ref={bus.barRef} className="h-full" style={{ width: '0%' }} />
            </div>
          </div>
        ))}
      </div>

      <div className="flex flex-col gap-1.5 border-t border-border-hard pt-2">
        <div className="grid grid-cols-4 gap-1">
          {monSources.map((s) => (
            <button
              key={s.id}
              type="button"
              onClick={() => setSource(s.id)}
              className={`hw-key min-h-[24px] text-[9px] font-bold ${
                source === s.id ? 'border-border-active text-border-active' : 'text-text-muted'
              }`}
            >
              {s.label}
            </button>
          ))}
        </div>

        <div className="flex items-center justify-between text-[10px] mt-0.5">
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
          className={`hw-key min-h-[30px] text-[11px] font-bold ${
            dim ? 'bg-status-warn text-bg-base border-status-warn' : 'text-text-secondary'
          }`}
        >
          {dim ? 'DIM ACTIVE (-20 dB)' : 'DIM (-20 dB)'}
        </button>
      </div>
    </aside>
  );
}
