import { useRef } from 'react';

interface ConsoleFaderProps {
  valueDb: number;
  onChange: (db: number) => void;
  ariaLabel: string;
  accent?: 'cyan' | 'red';
  showScale?: boolean;
}

const MIN_DB = -60;
const MAX_DB = 12;

/**
 * Broadcast-taper fader curve: gives ~62% of physical travel to -20..+12 dB
 * so fine dialogue rides around 0 dB Unity feel like a real hardware console.
 */
function dbToTravel(db: number): number {
  const c = Math.max(MIN_DB, Math.min(MAX_DB, db));
  if (c >= -20) return 0.38 + ((c + 20) / 32) * 0.62;
  return ((c - MIN_DB) / 40) * 0.38;
}

function travelToDb(t: number): number {
  const c = Math.max(0, Math.min(1, t));
  if (c >= 0.38) return -20 + ((c - 0.38) / 0.62) * 32;
  return MIN_DB + (c / 0.38) * 40;
}

const TICKS: ReadonlyArray<{ db: number; label: string }> = [
  { db: 12, label: '+12' },
  { db: 6, label: '+6' },
  { db: 0, label: '0' },
  { db: -6, label: '-6' },
  { db: -12, label: '-12' },
  { db: -20, label: '-20' },
  { db: -36, label: '-36' },
  { db: -60, label: '-∞' },
];

export function ConsoleFader({
  valueDb,
  onChange,
  ariaLabel,
  accent = 'cyan',
  showScale = true,
}: ConsoleFaderProps) {
  const trackRef = useRef<HTMLDivElement | null>(null);
  const travel = dbToTravel(valueDb);

  const updateFromClientY = (clientY: number, fine: boolean) => {
    const rect = trackRef.current?.getBoundingClientRect();
    if (!rect || rect.height <= 0) return;
    const rawT = 1 - (clientY - rect.top) / rect.height;
    const nextDb = travelToDb(rawT);
    const step = fine ? 0.1 : 0.5;
    const snapped = Math.round(nextDb / step) * step;
    onChange(Math.max(MIN_DB, Math.min(MAX_DB, Number(snapped.toFixed(1)))));
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    updateFromClientY(e.clientY, e.shiftKey);
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
    updateFromClientY(e.clientY, e.shiftKey);
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const delta = e.shiftKey ? 0.5 : 1.0;
    if (e.key === 'ArrowUp' || e.key === 'ArrowRight') {
      e.preventDefault();
      onChange(Math.min(MAX_DB, Number((valueDb + delta).toFixed(1))));
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowLeft') {
      e.preventDefault();
      onChange(Math.max(MIN_DB, Number((valueDb - delta).toFixed(1))));
    } else if (e.key === 'Home') {
      e.preventDefault();
      onChange(0);
    }
  };

  const unityPct = dbToTravel(0) * 100;
  const fillClass = accent === 'red' ? 'bg-status-rec/70' : 'bg-border-active/65';
  const capRidgeClass = accent === 'red' ? 'bg-status-rec' : 'bg-border-active';

  return (
    <div className="flex items-stretch h-full select-none">
      {showScale && (
        <div className="relative w-[22px] mr-0.5 text-[8px] font-mono text-text-muted">
          {TICKS.map((tk) => (
            <span
              key={tk.db}
              style={{ bottom: `${dbToTravel(tk.db) * 100}%` }}
              className={`absolute right-0.5 translate-y-1/2 leading-none tabular-nums ${
                tk.db === 0 ? 'text-border-active font-bold' : ''
              }`}
            >
              {tk.label}
            </span>
          ))}
        </div>
      )}

      <div
        ref={trackRef}
        role="slider"
        tabIndex={0}
        aria-label={ariaLabel}
        aria-valuemin={MIN_DB}
        aria-valuemax={MAX_DB}
        aria-valuenow={valueDb}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onDoubleClick={() => onChange(0)}
        onKeyDown={handleKeyDown}
        title="Drag to adjust · Shift+drag for fine trim · Double-click for 0.0 dB Unity"
        className="relative w-[28px] h-full flex items-center justify-center touch-none cursor-ns-resize focus:outline-none focus:ring-1 focus:ring-border-active"
      >
        <div className="relative w-[5px] h-full bg-[#090B10] border border-border-hard/80 rounded-sm overflow-hidden">
          <div
            className={`absolute bottom-0 left-0 right-0 ${fillClass}`}
            style={{ height: `${travel * 100}%` }}
          />
        </div>

        <div
          style={{ bottom: `${unityPct}%` }}
          className="absolute left-0 right-0 h-[1px] bg-border-active/70 pointer-events-none"
        />

        <div
          style={{ bottom: `calc(${travel * 100}% - 13px)` }}
          className="absolute left-[2px] right-[2px] h-[26px] rounded-[2px] border border-slate-500/80 bg-gradient-to-b from-slate-600 via-slate-800 to-slate-700 shadow-md flex items-center justify-center pointer-events-none"
        >
          <div className={`w-full h-[2px] ${capRidgeClass}`} />
        </div>
      </div>
    </div>
  );
}
