import { useEffect, useMemo, useRef } from 'react';
import type { ShowCueItem } from '../../ipc/types';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';

interface CueMarkerBarProps {
  cue: ShowCueItem;
}

const WF_BINS = 160;

function generateCueEnvelope(seed: string): number[] {
  let h = 2166136261;
  for (let i = 0; i < seed.length; i += 1) {
    h ^= seed.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  const out: number[] = [];
  for (let i = 0; i < WF_BINS; i += 1) {
    h = Math.imul(h ^ (i + 31), 1664525) + 1013904223;
    const raw = ((h >>> 0) % 1000) / 1000;
    const phrase = 0.55 + 0.45 * Math.sin((i / WF_BINS) * Math.PI * 5);
    out.push(0.14 + raw * 0.82 * phrase);
  }
  return out;
}

/** Pro-audio Show Playback Waveform + Beat Grid + A-B Loop Region + Cue Markers Deck Canvas. */
export function CueMarkerBar({ cue }: CueMarkerBarProps) {
  const { showPositionSec, setShowPositionSec, abLoopEnabled, abLoopStartSec, abLoopEndSec } =
    useDiagnosticsStore();
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const envelope = useMemo(() => generateCueEnvelope(cue.id + cue.title), [cue.id, cue.title]);
  const dur = Math.max(1, cue.durationSec);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx || typeof ctx.clearRect !== 'function') return;

    const w = canvas.clientWidth || 960;
    const h = canvas.clientHeight || 88;
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

    // Background trough
    ctx.fillStyle = '#0D1015';
    ctx.fillRect(0, 0, w, h);

    // Beat / Bar grid lines synced to cue.bpm (4/4 bar accents)
    const secPerBar = (60 / Math.max(40, cue.bpm)) * 4;
    const totalBars = Math.min(200, Math.floor(dur / secPerBar));
    for (let b = 0; b <= totalBars; b += 1) {
      const bx = Math.round(((b * secPerBar) / dur) * w);
      ctx.fillStyle = b % 4 === 0 ? 'rgba(255,255,255,0.14)' : 'rgba(255,255,255,0.05)';
      ctx.fillRect(bx, 0, 1, h);
    }

    // Center axis line
    ctx.fillStyle = 'rgba(255,255,255,0.08)';
    ctx.fillRect(0, Math.floor(h / 2), w, 1);

    // A-B Loop shaded region
    if (abLoopEnabled && abLoopEndSec > abLoopStartSec) {
      const xA = (abLoopStartSec / dur) * w;
      const xB = (abLoopEndSec / dur) * w;
      ctx.fillStyle = 'rgba(255, 176, 0, 0.16)';
      ctx.fillRect(xA, 0, xB - xA, h);
      ctx.fillStyle = '#FFB000';
      ctx.fillRect(xA, 0, 2, h);
      ctx.fillRect(xB, 0, 2, h);
    }

    // Symmetric stereo waveform bars
    const playPct = showPositionSec / dur;
    const barW = w / envelope.length;
    for (let i = 0; i < envelope.length; i += 1) {
      const amp = envelope[i];
      const barH = Math.max(4, amp * (h - 16));
      const y = (h - barH) / 2;
      const x = i * barW;
      const played = (i + 0.5) / envelope.length <= playPct;
      ctx.fillStyle = played ? '#00E5FF' : '#3A4A5E';
      ctx.fillRect(x, y, Math.max(1.5, barW - 1), barH);
    }

    // Cue Markers
    for (const m of cue.markers) {
      const mx = Math.round((m.sec / dur) * w);
      ctx.fillStyle = '#FF6D00';
      ctx.fillRect(mx, 0, 1.5, h);
      ctx.fillStyle = '#FFB000';
      ctx.font = 'bold 10px monospace';
      ctx.fillText(m.label, mx + 4, 12);
    }

    // Crisp playhead cursor
    const px = Math.round(playPct * w);
    ctx.fillStyle = '#FFFFFF';
    ctx.fillRect(px, 0, 2, h);
  }, [cue, envelope, dur, showPositionSec, abLoopEnabled, abLoopStartSec, abLoopEndSec]);

  const handleCanvasClick = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const ratio = rect.width > 0 ? Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width)) : 0;
    setShowPositionSec(Number((ratio * dur).toFixed(1)));
  };

  return (
    <div className="bg-bg-panel border border-border-hard p-2.5 flex flex-col gap-2">
      <div className="flex items-center justify-between font-mono text-xs">
        <span className="font-bold text-text-primary">{cue.title}</span>
        <span className="text-text-secondary tabular-nums">
          POS {showPositionSec.toFixed(1)}s / {cue.durationSec}s • {cue.bpm} BPM • LTC OFFSET {cue.ltcOffset}
        </span>
      </div>

      <canvas
        ref={canvasRef}
        onClick={handleCanvasClick}
        aria-label="Show Playback Waveform and Beat Grid"
        className="w-full h-[92px] block border border-border-soft cursor-pointer"
        title="Click anywhere on waveform to jump playhead"
      />

      <div className="flex flex-wrap items-center gap-1.5">
        {cue.markers.map((m) => (
          <button
            key={m.id}
            type="button"
            onClick={() => setShowPositionSec(m.sec)}
            className="hw-key px-2.5 py-1 text-[10px] font-mono text-text-secondary hover:text-border-active"
          >
            {m.label} ({m.sec}s)
          </button>
        ))}
      </div>
    </div>
  );
}
