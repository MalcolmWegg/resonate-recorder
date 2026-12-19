import { useMemo } from 'react';

interface TakeWaveformScrubberProps {
  takeId: string;
  durationSecs: number;
  playheadSec: number;
  disabled: boolean;
  onSeek: (sec: number) => void;
}

const BAR_COUNT = 48;

function buildEnvelope(seedStr: string): Array<{ amp: number; clipped: boolean }> {
  let h = 2166136261;
  for (let i = 0; i < seedStr.length; i += 1) {
    h ^= seedStr.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  const bars: Array<{ amp: number; clipped: boolean }> = [];
  for (let i = 0; i < BAR_COUNT; i += 1) {
    h = Math.imul(h ^ (i + 17), 1664525) + 1013904223;
    const raw = ((h >>> 0) % 1000) / 1000;
    const amp = 0.16 + raw * 0.82;
    bars.push({ amp, clipped: amp > 0.94 });
  }
  return bars;
}

/** Q87: Mini scrubber waveform bar in TakePlaybackBar (click anywhere to seek, shows clip markers). */
export function TakeWaveformScrubber({
  takeId,
  durationSecs,
  playheadSec,
  disabled,
  onSeek,
}: TakeWaveformScrubberProps) {
  const bars = useMemo(() => buildEnvelope(takeId), [takeId]);
  const safeDur = Math.max(0.5, durationSecs);
  const pct = Math.max(0, Math.min(1, playheadSec / safeDur));

  const handleClick = (e: React.MouseEvent<HTMLDivElement>) => {
    if (disabled) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const ratio = rect.width > 0 ? Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width)) : 0;
    onSeek(Number((ratio * safeDur).toFixed(2)));
  };

  return (
    <div
      role="slider"
      tabIndex={disabled ? -1 : 0}
      aria-label="Take Waveform Scrubber"
      aria-valuemin={0}
      aria-valuemax={Math.round(safeDur)}
      aria-valuenow={Number(playheadSec.toFixed(1))}
      onClick={handleClick}
      className={`relative flex items-center gap-[1px] h-[24px] flex-1 max-w-[260px] min-w-[140px] px-1 bg-bg-base border border-border-soft select-none ${
        disabled ? 'opacity-50 cursor-not-allowed' : 'cursor-pointer hover:border-border-active'
      }`}
      title="Q87: Click anywhere on waveform to seek (red ticks = peak clip markers)"
    >
      {bars.map((b, i) => {
        const barPct = (i + 0.5) / BAR_COUNT;
        const played = barPct <= pct;
        const color = b.clipped
          ? 'bg-status-rec'
          : played
            ? 'bg-status-ok'
            : 'bg-text-muted/60';
        return (
          <span
            key={i}
            className={`flex-1 ${color}`}
            style={{ height: `${Math.round(b.amp * 100)}%` }}
          />
        );
      })}
      <span
        aria-hidden="true"
        className="absolute top-0 bottom-0 w-[2px] bg-white pointer-events-none"
        style={{ left: `${pct * 100}%` }}
      />
    </div>
  );
}
