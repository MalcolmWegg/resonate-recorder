import { useEffect, useRef } from 'react';
import { getLatestMeterFrame, subscribeMeterFrames } from '../../ipc/meterBus';
import { useLayoutStore } from '../../stores/layoutStore';
import { useTransportStore } from '../../stores/transportStore';

export function TimecodeDisplay() {
  const tcRef = useRef<HTMLDivElement | null>(null);
  const transport = useTransportStore((s) => s.transport);
  const fps = useTransportStore((s) => s.fps);
  const tcSource = useTransportStore((s) => s.tcSource);
  const tcLocked = useTransportStore((s) => s.tcLocked);
  const tcFontSize = useLayoutStore((s) => s.tcFontSize);

  useEffect(() => {
    if (tcRef.current) {
      tcRef.current.textContent = getLatestMeterFrame().timecode;
    }
    return subscribeMeterFrames((frame) => {
      if (tcRef.current) {
        tcRef.current.textContent = frame.timecode;
      }
    });
  }, []);

  const tcColor =
    transport === 'recording'
      ? 'text-status-rec'
      : transport === 'pre_roll'
        ? 'text-status-warn'
        : 'text-text-primary';

  return (
    <div className="flex items-center gap-3 px-3 py-1.5 bg-bg-inset border border-border-hard">
      <div
        ref={tcRef}
        data-testid="hero-timecode"
        style={{ fontSize: `${tcFontSize}px`, lineHeight: 1 }}
        className={`font-mono font-bold tracking-tight tabular-nums ${tcColor}`}
      >
        01:23:45:00
      </div>
      <div className="flex flex-col gap-1 border-l border-border-soft pl-2.5">
        <span
          className={`font-mono text-[11px] font-bold px-1.5 py-0.5 border ${
            tcLocked
              ? 'border-status-ok text-status-ok'
              : 'border-status-warn text-status-warn'
          }`}
        >
          {tcLocked ? 'TC LOCKED' : 'FREE-RUN'}
        </span>
        <span className="font-mono text-[11px] text-text-secondary tabular-nums">
          {fps} FPS • {tcSource}
        </span>
      </div>
    </div>
  );
}
