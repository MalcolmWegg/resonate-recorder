import { useEffect, useRef } from 'react';
import { getLatestMeterFrame, subscribeMeterFrames } from '../../ipc/meterBus';
import type { MeterFrame } from '../../ipc/meterTypes';
import { useLayoutStore } from '../../stores/layoutStore';
import { AUTO_ROLL_BADGE } from '../timecode/autoRollText';
import { useTcStore } from '../../stores/tcStore';
import { useTransportStore } from '../../stores/transportStore';

function formatElapsed(frames: number, sampleRate: number): string {
  const totalSec = Math.max(0, Math.floor(frames / Math.max(1, sampleRate)));
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
}

export function TimecodeDisplay() {
  const tcRef = useRef<HTMLDivElement | null>(null);
  const elapsedRef = useRef<HTMLSpanElement | null>(null);
  const transport = useTransportStore((s) => s.transport);
  const fps = useTransportStore((s) => s.fps);
  const sampleRate = useTransportStore((s) => s.sampleRate);
  const tcSource = useTransportStore((s) => s.tcSource);
  const tcLocked = useTransportStore((s) => s.tcLocked);
  const tcStatus = useTcStore((s) => s.status);
  const userBits = useTcStore((s) => s.userBits);
  const autoRoll = AUTO_ROLL_BADGE[useTcStore((s) => s.autoRoll)];
  const openPanel = useTcStore((s) => s.setPanelOpen);
  const tcFontSize = useLayoutStore((s) => s.tcFontSize);

  useEffect(() => {
    const apply = (frame: MeterFrame) => {
      if (tcRef.current) tcRef.current.textContent = frame.timecode;
      if (elapsedRef.current) {
        const rate = frame.recSampleRate || sampleRate;
        elapsedRef.current.textContent = formatElapsed(frame.framesRecorded, rate);
      }
    };
    apply(getLatestMeterFrame());
    return subscribeMeterFrames(apply);
  }, [sampleRate]);

  // Q70: Red rolling, Green locked, Amber free-run/unlocked
  const tcColor =
    transport === 'recording'
      ? 'text-status-rec'
      : transport === 'pre_roll' || !tcLocked
        ? 'text-status-warn'
        : 'text-status-ok';

  return (
    <button
      type="button"
      aria-label="Timecode settings"
      title="Set timecode, mode and user bits"
      onClick={() => openPanel(true)}
      className="flex flex-1 items-center gap-3 px-3 py-1 bg-bg-inset border border-border-hard whitespace-nowrap text-left cursor-pointer hover:border-border-active"
    >
      {/* The digits change all the time. A press that begins on text which is gone at its end is no
          click in WebKit, so the presses go to the key itself. */}
      <div className="flex flex-col justify-center pointer-events-none">
        <div
          ref={tcRef}
          data-testid="hero-timecode"
          style={{ fontSize: `${tcFontSize}px`, lineHeight: 1 }}
          className={`font-mono font-bold tracking-tight tabular-nums ${tcColor}`}
        >
          --:--:--:--
        </div>
        <div className="flex items-center justify-between gap-2 mt-0.5 font-mono text-[11px] tabular-nums">
          <span className="text-text-muted uppercase">TAKE ELAPSED</span>
          <span
            ref={elapsedRef}
            data-testid="take-elapsed-timer"
            className={transport === 'recording' ? 'text-status-rec font-bold' : 'text-text-secondary'}
          >
            00:00
          </span>
        </div>
      </div>
      <div className="flex flex-col justify-center gap-1 self-stretch border-l pointer-events-none border-border-soft pl-2.5">
        <span
          className={`min-w-[84px] text-center font-mono text-[11px] font-bold px-1.5 py-0.5 border ${
            tcLocked
              ? 'border-status-ok text-status-ok'
              : 'border-status-warn text-status-warn'
          }`}
        >
          {tcStatus || (tcLocked ? 'TC LOCKED' : 'FREE-RUN')}
        </span>
        <span className="font-mono text-[11px] text-text-secondary tabular-nums">
          {fps} FPS • {tcSource}
        </span>
        {autoRoll && (
          <span
            data-testid="auto-roll-badge"
            className={`text-center font-mono text-[11px] font-bold px-1.5 border ${autoRoll.colour}`}
          >
            {autoRoll.text}
          </span>
        )}
        {userBits && (
          <span className="font-mono text-[11px] text-text-muted tabular-nums">UB {userBits}</span>
        )}
      </div>
    </button>
  );
}
