import { useEffect, useMemo, useState } from 'react';
import { cmdReadTakeWaveform, type WaveformBinDto } from '../../ipc/commands';
import { isDemo } from '../../ipc/demoMode';

interface TakeWaveformScrubberProps {
  takeId: string;
  filePath?: string | null;
  durationSecs: number;
  playheadSec: number;
  disabled: boolean;
  onSeek: (sec: number) => void;
  /** Fills the width of the PLAYBACK screen. */
  large?: boolean;
  /** Cue points 1-9, in seconds. */
  cues?: Record<number, number>;
}

const BAR_COUNT = 48;
const LARGE_BAR_COUNT = 256;
const NOT_READ: WaveformBinDto[] = [];

function buildFallbackEnvelope(seedStr: string): WaveformBinDto[] {
  let h = 2166136261;
  for (let i = 0; i < seedStr.length; i += 1) {
    h ^= seedStr.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  const bars: WaveformBinDto[] = [];
  for (let i = 0; i < BAR_COUNT; i += 1) {
    h = Math.imul(h ^ (i + 17), 1664525) + 1013904223;
    const raw = ((h >>> 0) % 1000) / 1000;
    const amp = 0.16 + raw * 0.82;
    bars.push({ amp, clipped: amp > 0.94 });
  }
  return bars;
}

/** Q87: Mini scrubber waveform bar — decodes real BWF WAV peaks via Rust when on disk. */
export function TakeWaveformScrubber({
  takeId,
  filePath,
  durationSecs,
  playheadSec,
  disabled,
  onSeek,
  large = false,
  cues,
}: TakeWaveformScrubberProps) {
  const fallback = useMemo(() => buildFallbackEnvelope(takeId), [takeId]);
  const [realBins, setRealBins] = useState<WaveformBinDto[] | null>(null);

  useEffect(() => {
    let cancelled = false;
    setRealBins(null);
    if (!filePath) return undefined;
    void cmdReadTakeWaveform(filePath, large ? LARGE_BAR_COUNT : BAR_COUNT)
      .then((bins) => {
        if (!cancelled && Array.isArray(bins) && bins.length > 0) {
          setRealBins(bins);
        }
      })
      .catch(() => null);
    return () => {
      cancelled = true;
    };
  }, [filePath, large]);

  // Never draw peaks or clips that were not read from the file.
  const bars = realBins ?? (isDemo() ? fallback : NOT_READ);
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
      className={`relative flex items-center gap-[1px] ${
        large ? 'h-[120px] w-full shrink-0' : 'h-[24px] flex-1 max-w-[260px] min-w-[140px] px-1'
      } bg-bg-base border border-border-soft select-none ${
        disabled ? 'opacity-50 cursor-not-allowed' : 'cursor-pointer hover:border-border-active'
      }`}
      title={
        realBins
          ? 'Q87: Real BWF WAV peak waveform (click anywhere to seek; red = clip)'
          : 'Q87: Waveform not read yet, or the file cannot be read (click anywhere to seek)'
      }
    >
      {bars.map((b, i) => {
        const barPct = (i + 0.5) / bars.length;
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
            style={{ height: `${Math.max(large ? 1 : 8, Math.round(b.amp * 100))}%` }}
          />
        );
      })}
      {Object.entries(cues ?? {}).map(([n, sec]) => (
        <span
          key={n}
          data-cue={n}
          aria-hidden="true"
          className="absolute top-0 bottom-0 border-l border-status-warn pointer-events-none"
          style={{ left: `${Math.min(1, sec / safeDur) * 100}%` }}
        >
          <span className="bg-status-warn text-text-inverse px-1 font-mono text-[10px] font-bold">{n}</span>
        </span>
      ))}
      <span
        aria-hidden="true"
        className="absolute top-0 bottom-0 w-[2px] bg-white pointer-events-none"
        style={{ left: `${pct * 100}%` }}
      />
    </div>
  );
}
