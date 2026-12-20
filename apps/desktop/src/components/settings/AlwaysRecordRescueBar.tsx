import type { TakeEntry } from '../../ipc/types';
import { useState } from 'react';

interface AlwaysRecordRescueBarProps {
  onRescueDuration: (secs: number) => void;
  onRescueTcRange: (tcIn: string, tcOut: string) => void;
}

/** 1-click duration rescue + exact TC IN / TC OUT recovery controls for Always-Record. */
export function AlwaysRecordRescueBar({
  onRescueDuration,
  onRescueTcRange,
}: AlwaysRecordRescueBarProps) {
  const [tcIn, setTcIn] = useState('01:00:00:00');
  const [tcOut, setTcOut] = useState('01:01:30:00');

  return (
    <div className="flex flex-col gap-2 pt-2 border-t border-border-soft">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-text-muted uppercase">QUICK RESCUE TO ACTIVE ROLL:</span>
        <div className="flex flex-wrap items-center gap-1">
          {[60, 180, 300, 600].map((secs) => (
            <button
              key={secs}
              type="button"
              onClick={() => onRescueDuration(secs)}
              className="hw-key px-2.5 py-1 text-[10px] border-status-warn text-status-warn"
            >
              RESCUE {secs / 60}M
            </button>
          ))}
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-text-muted uppercase">RECOVER BY TIMECODE RANGE:</span>
        <div className="flex flex-wrap items-center gap-1.5">
          <label className="flex items-center gap-1">
            <span className="text-[10px] text-text-muted">TC IN</span>
            <input
              type="text"
              value={tcIn}
              onChange={(e) => setTcIn(e.target.value)}
              placeholder="HH:MM:SS:FF"
              aria-label="Rescue Timecode In"
              className="w-[104px] bg-bg-inset border border-border-hard px-1.5 py-1 text-center text-text-primary tabular-nums"
            />
          </label>
          <span className="text-text-muted">→</span>
          <label className="flex items-center gap-1">
            <span className="text-[10px] text-text-muted">TC OUT</span>
            <input
              type="text"
              value={tcOut}
              onChange={(e) => setTcOut(e.target.value)}
              placeholder="HH:MM:SS:FF"
              aria-label="Rescue Timecode Out"
              className="w-[104px] bg-bg-inset border border-border-hard px-1.5 py-1 text-center text-text-primary tabular-nums"
            />
          </label>
          <button
            type="button"
            onClick={() => onRescueTcRange(tcIn.trim(), tcOut.trim())}
            className="hw-key px-2.5 py-1 text-[10px] border-border-active text-border-active font-bold"
          >
            RESCUE TC RANGE
          </button>
        </div>
      </div>
    </div>
  );
}

export function buildDemoRescueTake(opts: {
  scene: string;
  take: number;
  roll: string;
  tcStart: string;
  durationSecs: number;
  trackCount: number;
  notes: string;
  suffix: string;
}): TakeEntry {
  const mins = Math.floor(opts.durationSecs / 60);
  const secs = opts.durationSecs % 60;
  return {
    id: `rescue-${Date.now()}`,
    scene: opts.scene,
    take: opts.take,
    roll: opts.roll,
    tcStart: opts.tcStart,
    durationSecs: opts.durationSecs,
    durationTc: `00:${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`,
    trackCount: opts.trackCount,
    circled: false,
    wildTrack: true,
    falseTake: false,
    notes: opts.notes,
    filename: `${opts.scene}_T${String(opts.take).padStart(2, '0')}_${opts.suffix}.WAV`,
    verified: true,
    trackNames: ['Mix L', 'Mix R'],
  };
}
