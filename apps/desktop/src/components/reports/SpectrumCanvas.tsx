import { useEffect, useRef, useState } from 'react';
import { cmdWatchSpectrum } from '../../ipc/commands';
import { getLatestMeterFrame } from '../../ipc/meterBus';
import { onEveryFrame, writeText } from '../../ipc/paint';
import { binIndexToHz, formatHz, hzToNote, normXToHz } from './spectrumPalette';
import {
  AXIS_LEFT,
  AXIS_RIGHT,
  drawFftPane,
  fftPicture,
  FLOOR_DB,
} from './spectrumRenderer';
import { loadSpan, saveSpan, WATERFALL_SPANS, WaterfallHistory } from './waterfallHistory';
import { drawWaterfallPane, type WaterfallView } from './waterfallRenderer';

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
  const [spanSecs, setSpanSecs] = useState(loadSpan);
  const [hover, setHover] = useState<HoverReadout | null>(null);

  const fftRef = useRef<HTMLCanvasElement | null>(null);
  const wfRef = useRef<HTMLCanvasElement | null>(null);
  const peakBadgeRef = useRef<HTMLSpanElement | null>(null);

  const peakBinsRef = useRef<Float32Array>(new Float32Array(64).fill(FLOOR_DB));
  const smoothBinsRef = useRef<Float32Array>(new Float32Array(64).fill(FLOOR_DB));
  const historyRef = useRef(new WaterfallHistory(64));
  const viewRef = useRef<WaterfallView | null>(null);
  const pausedAtRef = useRef(0);
  const spanRef = useRef(spanSecs);
  const hoverNormXRef = useRef<number | null>(null);
  const pausedRef = useRef(paused);
  const peakHoldRef = useRef(peakHoldOn);

  pausedRef.current = paused;
  spanRef.current = spanSecs;
  peakHoldRef.current = peakHoldOn;

  useEffect(() => {
    const syncSizes = () => {
      const dpr = Math.min(2, window.devicePixelRatio || 1);
      for (const el of [fftRef.current, wfRef.current]) {
        if (!el) continue;
        const targetW = Math.max(1, Math.floor((el.clientWidth || 900) * dpr));
        const targetH = Math.max(1, Math.floor((el.clientHeight || 200) * dpr));
        if (el.width !== targetW || el.height !== targetH) {
          el.width = targetW;
          el.height = targetH;
        }
      }
    };
    viewRef.current = null;
    syncSizes();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(syncSizes);
    for (const el of [fftRef.current, wfRef.current]) if (el) ro.observe(el);
    const forget = () => {
      viewRef.current = null;
    };
    const waterfall = wfRef.current;
    waterfall?.addEventListener('contextrestored', forget);
    return () => {
      ro.disconnect();
      waterfall?.removeEventListener('contextrestored', forget);
    };
  }, [mode]);

  useEffect(() => {
    let lastPeakLabelMs = 0;
    let askedMs = -Infinity;
    /** What the curves look like now. */
    let shown = '';

    return onEveryFrame((now, again) => {
      // All of the waterfall again takes a while: only when it was away.
      if (again === 'lost') viewRef.current = null;
      const dpr = Math.min(2, window.devicePixelRatio || 1);
      const rawBins = getLatestMeterFrame().spectrumBins;
      const n = rawBins.length;
      if (now - askedMs >= 1000) {
        askedMs = now;
        void cmdWatchSpectrum();
      }
      if (n === 0) {
        // Not worked out yet. What was seen so far stays.
        if (again) shown = '';
        return;
      }
      if (smoothBinsRef.current.length !== n) {
        smoothBinsRef.current = new Float32Array(n).fill(FLOOR_DB);
        peakBinsRef.current = new Float32Array(n).fill(FLOOR_DB);
        historyRef.current = new WaterfallHistory(n);
        viewRef.current = null;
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
        historyRef.current.push(now, smooth);
        pausedAtRef.current = now;
        if (peakBadgeRef.current && now - lastPeakLabelMs > 180) {
          lastPeakLabelMs = now;
          const hz = binIndexToHz(domIdx, n);
          writeText(
            peakBadgeRef.current,
            domDb > -88 ? `PEAK ${formatHz(hz)} (${hzToNote(hz)}) ${domDb.toFixed(1)} dB` : 'PEAK —',
          );
        }
      }

      if (fftRef.current && (mode === 'both' || mode === 'fft')) {
        const picture = fftPicture(fftRef.current, dpr, smooth, peaks, peakHoldRef.current, hoverNormXRef.current);
        if (again || picture !== shown) {
          drawFftPane(fftRef.current, dpr, smooth, peaks, peakHoldRef.current, hoverNormXRef.current);
          shown = picture;
        }
      }
      if (wfRef.current && (mode === 'both' || mode === 'waterfall')) {
        // Paused: the picture stands still, but another time setting can still be drawn.
        viewRef.current = drawWaterfallPane(
          wfRef.current,
          dpr,
          historyRef.current,
          pausedAtRef.current,
          spanRef.current,
          viewRef.current,
        );
      }
    });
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
    <div className="bg-bg-panel border border-border-hard p-2.5 flex flex-col gap-1.5 flex-1 min-h-[300px]">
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
          {mode !== 'fft' && (
            <div role="group" aria-label="Waterfall time" className="flex items-center gap-1 mx-1.5">
              <span className="font-mono text-[10px] text-text-muted">TIME</span>
              {WATERFALL_SPANS.map((s) => (
                <button
                  key={s.secs}
                  type="button"
                  aria-pressed={spanSecs === s.secs}
                  title={`Show the last ${s.secs < 60 ? `${s.secs} seconds` : `${s.secs / 60} min`} in the waterfall`}
                  onClick={() => {
                    setSpanSecs(s.secs);
                    saveSpan(s.secs);
                  }}
                  className={`hw-key px-2 py-1 text-[10px] font-mono ${
                    spanSecs === s.secs ? 'border-border-active text-border-active' : 'text-text-secondary'
                  }`}
                >
                  {s.label}
                </button>
              ))}
            </div>
          )}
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
          className="w-full h-0 flex-[2] min-h-[90px] border border-border-soft block cursor-crosshair bg-[#07080D]"
        />
      )}
      {(mode === 'both' || mode === 'waterfall') && (
        <canvas
          ref={wfRef}
          onMouseMove={handleMouseMove}
          onMouseLeave={handleMouseLeave}
          className="w-full h-0 flex-[3] min-h-[110px] border border-border-soft block cursor-crosshair bg-[#05060E]"
        />
      )}
    </div>
  );
}
