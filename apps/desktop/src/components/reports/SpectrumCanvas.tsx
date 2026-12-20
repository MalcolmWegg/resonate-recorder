import { useEffect, useRef, useState } from 'react';
import { getLatestMeterFrame } from '../../ipc/meterBus';
import { binIndexToHz, formatHz, hzToNote, normXToHz } from './spectrumPalette';
import {
  AXIS_LEFT,
  AXIS_RIGHT,
  drawFftPane,
  drawWaterfallPane,
  FLOOR_DB,
} from './spectrumRenderer';

interface HoverReadout {
  normX: number;
  hz: number;
  db: number;
  note: string;
}

/**
 * Spectroid-Grade Real-Time FFT Spectrum Analyzer + Scrolling Waterfall Spectrogram.
 */
export function SpectrumCanvas() {
  const [mode, setMode] = useState<'both' | 'fft' | 'waterfall'>('both');
  const [peakHoldOn, setPeakHoldOn] = useState(true);
  const [paused, setPaused] = useState(false);
  const [hover, setHover] = useState<HoverReadout | null>(null);

  const containerRef = useRef<HTMLDivElement | null>(null);
  const fftRef = useRef<HTMLCanvasElement | null>(null);
  const wfRef = useRef<HTMLCanvasElement | null>(null);
  const peakBadgeRef = useRef<HTMLSpanElement | null>(null);

  const peakBinsRef = useRef<Float32Array>(new Float32Array(64).fill(FLOOR_DB));
  const smoothBinsRef = useRef<Float32Array>(new Float32Array(64).fill(FLOOR_DB));
  const hoverNormXRef = useRef<number | null>(null);
  const pausedRef = useRef(paused);
  const peakHoldRef = useRef(peakHoldOn);

  pausedRef.current = paused;
  peakHoldRef.current = peakHoldOn;

  useEffect(() => {
    const syncSizes = () => {
      const widthCss = Math.max(480, Math.floor(containerRef.current?.clientWidth ?? 900) - 20);
      const dpr = Math.min(2, window.devicePixelRatio || 1);
      for (const [el, hCss] of [
        [fftRef.current, mode === 'fft' ? 280 : 185],
        [wfRef.current, mode === 'waterfall' ? 280 : 155],
      ] as const) {
        if (!el) continue;
        const targetW = Math.floor(widthCss * dpr);
        const targetH = Math.floor(hCss * dpr);
        if (el.width !== targetW || el.height !== targetH) {
          el.width = targetW;
          el.height = targetH;
        }
      }
    };
    syncSizes();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(syncSizes);
    if (containerRef.current) ro.observe(containerRef.current);
    return () => ro.disconnect();
  }, [mode]);

  useEffect(() => {
    let rafId = 0;
    let lastPeakLabelMs = 0;

    const render = () => {
      const dpr = Math.min(2, window.devicePixelRatio || 1);
      const rawBins = getLatestMeterFrame().spectrumBins;
      const n = rawBins.length;
      if (smoothBinsRef.current.length !== n) {
        smoothBinsRef.current = new Float32Array(n).fill(FLOOR_DB);
        peakBinsRef.current = new Float32Array(n).fill(FLOOR_DB);
      }
      const smooth = smoothBinsRef.current;
      const peaks = peakBinsRef.current;

      if (!pausedRef.current) {
        let domIdx = 0;
        let domDb = FLOOR_DB;
        for (let i = 0; i < n; i += 1) {
          const v = Math.max(FLOOR_DB, Math.min(0, rawBins[i] ?? FLOOR_DB));
          smooth[i] =
            v > smooth[i] ? smooth[i] + (v - smooth[i]) * 0.62 : smooth[i] + (v - smooth[i]) * 0.22;
          if (smooth[i] > peaks[i]) peaks[i] = smooth[i];
          else peaks[i] = Math.max(smooth[i], peaks[i] - 0.045);
          if (smooth[i] > domDb) {
            domDb = smooth[i];
            domIdx = i;
          }
        }
        const now = performance.now();
        if (peakBadgeRef.current && now - lastPeakLabelMs > 180) {
          lastPeakLabelMs = now;
          const hz = binIndexToHz(domIdx, n);
          peakBadgeRef.current.textContent =
            domDb > -88 ? `PEAK ${formatHz(hz)} (${hzToNote(hz)}) ${domDb.toFixed(1)} dB` : 'PEAK —';
        }
      }

      if (fftRef.current && (mode === 'both' || mode === 'fft')) {
        drawFftPane(fftRef.current, dpr, smooth, peaks, peakHoldRef.current, hoverNormXRef.current);
      }
      if (wfRef.current && (mode === 'both' || mode === 'waterfall') && !pausedRef.current) {
        drawWaterfallPane(wfRef.current, dpr, smooth);
      }

      rafId = window.requestAnimationFrame(render);
    };

    rafId = window.requestAnimationFrame(render);
    return () => window.cancelAnimationFrame(rafId);
  }, [mode]);

  const handleMouseMove = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const plotW = Math.max(1, rect.width - AXIS_LEFT - AXIS_RIGHT);
    const normX = Math.max(0, Math.min(1, (e.clientX - rect.left - AXIS_LEFT) / plotW));
    hoverNormXRef.current = normX;
    const hz = normXToHz(normX);
    const arr = smoothBinsRef.current;
    const idx = Math.min(arr.length - 1, Math.round(normX * (arr.length - 1)));
    setHover({ normX, hz, db: arr[idx] ?? FLOOR_DB, note: hzToNote(hz) });
  };

  const handleMouseLeave = () => {
    hoverNormXRef.current = null;
    setHover(null);
  };

  return (
    <div ref={containerRef} className="bg-bg-panel border border-border-hard p-2.5 flex flex-col gap-1.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2.5">
          <span className="font-mono text-xs font-bold uppercase text-border-active">
            REAL-TIME FFT SPECTRUM & WATERFALL SPECTROGRAM (20Hz–20kHz)
          </span>
          <span
            ref={peakBadgeRef}
            className="font-mono text-[10px] px-2 py-0.5 bg-bg-inset border border-status-warn/50 text-status-warn tabular-nums"
          >
            PEAK —
          </span>
          {hover && (
            <span className="font-mono text-[10px] px-2 py-0.5 bg-bg-inset border border-border-active/60 text-text-primary tabular-nums">
              {formatHz(hover.hz)} {hover.note ? `(${hover.note})` : ''} · {hover.db.toFixed(1)} dBFS
            </span>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-1">
          <button
            type="button"
            onClick={() => setPeakHoldOn((v) => !v)}
            className={`hw-key px-2 py-1 text-[10px] font-mono ${
              peakHoldOn ? 'border-status-warn text-status-warn' : 'text-text-muted'
            }`}
          >
            PEAK HOLD
          </button>
          <button
            type="button"
            onClick={() => peakBinsRef.current.fill(FLOOR_DB)}
            className="hw-key px-2 py-1 text-[10px] font-mono text-text-secondary"
          >
            RESET
          </button>
          <button
            type="button"
            onClick={() => setPaused((v) => !v)}
            className={`hw-key px-2 py-1 text-[10px] font-mono ${
              paused ? 'border-status-rec text-status-rec' : 'text-text-secondary'
            }`}
          >
            {paused ? 'PAUSED' : 'LIVE'}
          </button>
          {(['both', 'fft', 'waterfall'] as const).map((m) => (
            <button
              key={m}
              type="button"
              onClick={() => setMode(m)}
              className={`hw-key px-2 py-1 text-[10px] font-mono uppercase ${
                mode === m ? 'border-border-active text-border-active' : 'text-text-secondary'
              }`}
            >
              {m}
            </button>
          ))}
        </div>
      </div>

      {(mode === 'both' || mode === 'fft') && (
        <canvas
          ref={fftRef}
          onMouseMove={handleMouseMove}
          onMouseLeave={handleMouseLeave}
          className={`w-full ${mode === 'fft' ? 'h-[280px]' : 'h-[185px]'} border border-border-soft block cursor-crosshair bg-[#07080D]`}
        />
      )}
      {(mode === 'both' || mode === 'waterfall') && (
        <canvas
          ref={wfRef}
          onMouseMove={handleMouseMove}
          onMouseLeave={handleMouseLeave}
          className={`w-full ${mode === 'waterfall' ? 'h-[280px]' : 'h-[155px]'} border border-border-soft block cursor-crosshair bg-[#05060E]`}
        />
      )}
    </div>
  );
}
