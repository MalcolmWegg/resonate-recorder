import { useEffect, useRef } from 'react';
import type { ShowCueItem } from '../../ipc/types';
import type { CuePoints } from '../../stores/takeCuesStore';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';
import { useSongTools } from '../../stores/songTools';
import { useTransportStore } from '../../stores/transportStore';
import { beatAt, beatSecs, onBeat, songTc } from './songGrid';

/** Beats and numbered bars (4/4), as many as there is room for. Only with a tempo. */
function drawGrid(ctx: CanvasRenderingContext2D, cue: ShowCueItem, w: number, h: number) {
  const every = beatSecs(cue);
  const first = beatAt(cue, 0);
  if (every === null || first === null) return;
  const px = (every / Math.max(0.001, cue.durationSec)) * w;
  const step = [1, 4, 16, 64].find((n) => n * px >= 5) ?? 256;
  const named = [4, 8, 16, 32, 64].find((n) => n * px >= 26) ?? 256;
  ctx.font = '9px monospace';
  for (let beat = Math.ceil(first / step) * step; (beat - first) * px <= w; beat += step) {
    const x = Math.round((beat - first) * px);
    ctx.fillStyle = beat % 4 === 0 ? 'rgba(255,255,255,0.22)' : 'rgba(255,255,255,0.08)';
    ctx.fillRect(x, 0, 1, h);
    if (beat < 0 || beat % named !== 0) continue;
    ctx.fillStyle = 'rgba(255,255,255,0.55)';
    ctx.fillText(String(beat / 4 + 1), x + 3, h - 4);
  }
}

interface CueMarkerBarProps {
  cue: ShowCueItem;
  points?: CuePoints;
}

/** Show Playback waveform (real decoded peaks) + beat grid + A-B loop region + cue markers. */
export function CueMarkerBar({ cue, points }: CueMarkerBarProps) {
  const { showPositionSec, seekShow, abLoopEnabled, abLoopStartSec, abLoopEndSec } =
    useDiagnosticsStore();
  const snap = useSongTools((s) => s.snap);
  const fps = useTransportStore((s) => s.fps);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const envelope = cue.peaks;
  const dur = Math.max(0.001, cue.durationSec);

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

    drawGrid(ctx, cue, w, h);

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
    const barW = w / Math.max(1, envelope.length);
    for (let i = 0; i < envelope.length; i += 1) {
      const amp = envelope[i];
      const barH = Math.max(1, amp * (h - 16));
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

    // Cue points 1-9
    ctx.font = 'bold 11px monospace';
    for (const [n, sec] of Object.entries(points ?? {})) {
      const x = Math.round((sec / dur) * w);
      ctx.fillStyle = '#FFB000';
      ctx.fillRect(x, 0, 2, h);
      // At the end of the song the flag points back, or it would be cut off.
      const flag = x > w - 16 ? x - 14 : x;
      ctx.fillRect(flag, h - 15, 14, 15);
      ctx.fillStyle = '#0D1015';
      ctx.fillText(n, flag + 4, h - 4);
    }

    // Crisp playhead cursor
    const px = Math.round(playPct * w);
    ctx.fillStyle = '#FFFFFF';
    ctx.fillRect(px, 0, 2, h);
  }, [cue, points, envelope, dur, showPositionSec, abLoopEnabled, abLoopStartSec, abLoopEndSec]);

  const handleCanvasClick = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const ratio = rect.width > 0 ? Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width)) : 0;
    seekShow(snap ? onBeat(cue, ratio * dur) : ratio * dur);
  };

  return (
    <div className="bg-bg-panel border border-border-hard p-2.5 flex flex-col gap-2">
      <div className="flex items-center justify-between font-mono text-xs">
        <span className="font-bold text-text-primary">{cue.title}</span>
        <span className="text-text-secondary tabular-nums">
          <span aria-label="Timecode of the song">TC {songTc(cue.ltcOffset, showPositionSec, fps) ?? '—'}</span> • POS{' '}
          {showPositionSec.toFixed(1)}s / {cue.durationSec.toFixed(1)}s • {cue.bpm ?? '—'} BPM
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
            onClick={() => seekShow(m.sec)}
            className="hw-key px-2.5 py-1 text-[10px] font-mono text-text-secondary hover:text-border-active"
          >
            {m.label} ({m.sec}s)
          </button>
        ))}
      </div>
    </div>
  );
}
