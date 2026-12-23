import { useEffect, useRef } from 'react';
import { subscribeMeterFrames } from '../../ipc/meterBus';

const FLOOR_DB = -60;

/** Name and live level of one output bus, painted without React re-renders. */
export function BusLevelBar({ busIndex, label, on }: { busIndex: number; label: string; on: boolean }) {
  const barRef = useRef<HTMLDivElement | null>(null);
  const dbRef = useRef<HTMLSpanElement | null>(null);

  useEffect(() => {
    let last = 0;
    const paint = (db: number) => {
      if (barRef.current) {
        const pct = ((Math.min(0, Math.max(FLOOR_DB, db)) - FLOOR_DB) / -FLOOR_DB) * 100;
        barRef.current.style.width = `${pct}%`;
        barRef.current.style.backgroundColor = db >= -6 ? 'var(--color-warn)' : 'var(--color-ok)';
      }
      if (dbRef.current) {
        dbRef.current.textContent = !on ? 'OFF' : db <= FLOOR_DB ? '-∞ dB' : `${db.toFixed(0)} dB`;
      }
    };
    paint(-96);
    if (!on) return;
    return subscribeMeterFrames((frame) => {
      const now = performance.now();
      if (now - last < 66) return;
      last = now;
      paint(frame.busPeaksDbfs?.[busIndex] ?? -96);
    });
  }, [busIndex, on]);

  return (
    <>
      <div className="flex items-center justify-between gap-2">
        <span className="font-bold text-text-primary">{label}</span>
        <span ref={dbRef} className="text-[10px] text-text-muted tabular-nums" />
      </div>
      <div className="w-full h-1.5 bg-bg-inset mt-1 overflow-hidden">
        <div ref={barRef} className="h-full" />
      </div>
    </>
  );
}
