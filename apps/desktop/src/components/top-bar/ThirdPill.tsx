import { useEffect } from 'react';
import { useThirdStore } from '../../stores/thirdStore';

const LOOK_EVERY_MS = 1500;

/** The third drive at a glance. Nothing for who uses none. */
export function ThirdPill() {
  const third = useThirdStore((s) => s.third);
  const look = useThirdStore((s) => s.look);
  useEffect(() => {
    void look();
    const timer = window.setInterval(() => void look(), LOOK_EVERY_MS);
    return () => window.clearInterval(timer);
  }, [look]);

  if (!third || !third.dir) return null;
  const { state, waiting } = third;
  const [text, color] =
    state === 'BUSY'
      ? ['COPYING', 'border-border-active text-border-active']
      : state === 'FULL' || state === 'FAULT'
        ? [state, 'border-status-rec text-status-rec']
        : state === 'AWAY'
          ? [waiting > 0 ? `${waiting} WAIT` : 'AWAY', 'border-status-warn text-status-warn']
          : third.problems.length > 0
            ? ['CHECK', 'border-status-warn text-status-warn']
            : waiting > 0
              ? [`${waiting} WAIT`, 'border-border-active text-border-active']
              : ['OK', 'border-status-ok text-status-ok'];
  return (
    <div
      data-testid="third-pill"
      className={`flex items-center gap-1.5 border px-2 py-0.5 bg-bg-inset font-mono text-[10px] tabular-nums ${color}`}
      title={`Third drive: ${third.at || third.dir} • ${third.onIt} takes on it, ${waiting} not yet • ${third.freeGb} GB free`}
    >
      <span className="font-semibold">3RD</span>
      <span>{text}</span>
    </div>
  );
}
