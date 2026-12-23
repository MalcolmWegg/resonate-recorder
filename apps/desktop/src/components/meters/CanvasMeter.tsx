import { useEffect, useRef } from 'react';
import { broadcastScaleNorm, getLatestMeterFrame } from '../../ipc/meterBus';
import { clearClipsAction } from '../../stores/actions';
import { useLayoutStore } from '../../stores/layoutStore';

interface CanvasMeterProps {
  channelIndex: number;
  orientation: 'horizontal' | 'vertical';
  armed: boolean;
  /** `input` = a hardware input of the interface, patched or not (no peak hold, no clip latch). */
  source?: 'track' | 'input';
}

const TICKS_DBFS = [-48, -36, -24, -20, -12, -6, -3];

/**
 * Isolated 60fps HiDPI HTML5 Canvas Peak/RMS/2s-Peak-Hold/Clip-Latch meter.
 * Uses ResizeObserver + devicePixelRatio so bars and 1px ticks stay razor-sharp
 * at any Windows DPI or monitor width with zero React re-renders at 60Hz.
 */
export function CanvasMeter({ channelIndex, orientation, armed, source = 'track' }: CanvasMeterProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const sizeRef = useRef<{ w: number; h: number }>({
    w: orientation === 'horizontal' ? 320 : 24,
    h: orientation === 'horizontal' ? 18 : 160,
  });

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;

    const syncSize = () => {
      const rect = canvas.getBoundingClientRect();
      const cssW = Math.max(16, Math.round(rect.width || (orientation === 'horizontal' ? 320 : 24)));
      const cssH = Math.max(12, Math.round(rect.height || (orientation === 'horizontal' ? 18 : 160)));
      const dpr = Math.min(3, window.devicePixelRatio || 1);
      sizeRef.current = { w: cssW, h: cssH };
      const targetW = Math.round(cssW * dpr);
      const targetH = Math.round(cssH * dpr);
      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }
    };

    syncSize();
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(syncSize) : null;
    ro?.observe(canvas);

    let rafId = 0;
    const draw = () => {
      const ctx = canvas.getContext('2d');
      if (ctx) {
        const dpr = Math.min(3, window.devicePixelRatio || 1);
        const { w, h } = sizeRef.current;
        if (typeof ctx.setTransform === 'function') {
          ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        }

        const frame = getLatestMeterFrame();
        const track = source === 'track';
        const peak = (track ? frame.peaksDbfs : frame.inputPeaksDbfs)?.[channelIndex] ?? -60;
        const rms = track ? (frame.rmsDbfs[channelIndex] ?? -60) : -60;
        const hold = track ? (frame.peakHoldDbfs[channelIndex] ?? -60) : -60;
        const clip = track ? (frame.clipped[channelIndex] ?? false) : peak >= -0.5;

        const peakN = broadcastScaleNorm(peak);
        const rmsN = broadcastScaleNorm(rms);
        const holdN = broadcastScaleNorm(hold);
        const warnStart = broadcastScaleNorm(-12);
        const hotStart = broadcastScaleNorm(-3);

        ctx.fillStyle = '#111419';
        ctx.fillRect(0, 0, w, h);

        if (orientation === 'horizontal') {
          const clipW = 12;
          const gap = 3;
          const barW = Math.max(16, w - clipW - gap);
          const barY = 3;
          const barH = Math.max(6, h - 6);

          // Subtle trough background
          ctx.fillStyle = '#11151B';
          ctx.fillRect(0, barY, barW, barH);

          const drawSeg = (from: number, to: number, color: string) => {
            if (to <= from) return;
            const x0 = Math.round(from * barW);
            const x1 = Math.round(to * barW);
            if (x1 <= x0) return;
            ctx.fillStyle = color;
            ctx.fillRect(x0, barY, x1 - x0, barH);
          };

          const alpha = armed ? '' : '55';
          drawSeg(0, Math.min(peakN, warnStart), `#00C853${alpha}`);
          drawSeg(warnStart, Math.min(peakN, hotStart), `#FFB000${alpha}`);
          drawSeg(hotStart, peakN, `#FF2A2A${alpha}`);

          // Q76: Smooth crisp Reaper/Pro Tools digital peak bar (no chunky LED block dividers)

          // Optional RMS indicator line (off by default for clean broadcast bars)
          if (useLayoutStore.getState().showRmsOverlay && rmsN > 0.01) {
            ctx.fillStyle = armed ? 'rgba(0, 229, 255, 0.85)' : 'rgba(0, 229, 255, 0.35)';
            ctx.fillRect(0, Math.floor(h / 2) - 1, Math.round(rmsN * barW), 2);
          }

          // Scale tick grid (-20 dBFS highlighted)
          for (const db of TICKS_DBFS) {
            const tx = Math.round(broadcastScaleNorm(db) * barW);
            ctx.fillStyle = db === -20 ? 'rgba(255,255,255,0.55)' : 'rgba(255,255,255,0.14)';
            ctx.fillRect(tx, 0, 1, h);
          }

          // 2s Peak hold line (only draw when above floor)
          if (holdN > 0.01) {
            const hx = Math.min(barW - 2, Math.max(0, Math.round(holdN * barW)));
            ctx.fillStyle = '#FFFFFF';
            ctx.fillRect(hx, 1, 2, h - 2);
          }

          // Blinking red clip latch (> -0.5 dBFS)
          const blinkOn = Math.floor(performance.now() / 500) % 2 === 0;
          ctx.fillStyle = clip ? (blinkOn ? '#FF2A2A' : '#7A1515') : '#222832';
          ctx.fillRect(w - clipW, 2, clipW - 1, h - 4);
        } else {
          const clipH = 10;
          const barH = Math.max(10, h - clipH - 3);
          const yOf = (norm: number) => clipH + 2 + (1 - norm) * barH;
          const drawV = (from: number, to: number, color: string) => {
            if (to <= from) return;
            ctx.fillStyle = color;
            const yTop = Math.round(yOf(to));
            const yBot = Math.round(yOf(from));
            ctx.fillRect(3, yTop, w - 6, Math.max(1, yBot - yTop));
          };
          drawV(0, Math.min(peakN, warnStart), '#00C853');
          drawV(warnStart, Math.min(peakN, hotStart), '#FFB000');
          drawV(hotStart, peakN, '#FF2A2A');

          if (holdN > 0.01) {
            ctx.fillStyle = '#FFFFFF';
            ctx.fillRect(2, Math.round(yOf(holdN)), w - 4, 2);
          }

          const blinkOn = Math.floor(performance.now() / 500) % 2 === 0;
          ctx.fillStyle = clip ? (blinkOn ? '#FF2A2A' : '#7A1515') : '#222832';
          ctx.fillRect(2, 1, w - 4, clipH - 1);
        }
      }
      rafId = window.requestAnimationFrame(draw);
    };

    rafId = window.requestAnimationFrame(draw);
    return () => {
      ro?.disconnect();
      window.cancelAnimationFrame(rafId);
    };
  }, [channelIndex, orientation, armed, source]);

  return (
    <canvas
      ref={canvasRef}
      onClick={source === 'track' ? () => clearClipsAction(channelIndex) : undefined}
      title={
        source === 'track'
          ? 'Peak / RMS (-20 dBFS ref, 2s peak hold). Click to clear clip latch.'
          : `Level on hardware input ${channelIndex + 1}`
      }
      className={
        orientation === 'horizontal'
          ? `w-full h-[18px] block border border-border-soft ${source === 'track' ? 'cursor-pointer' : ''}`
          : 'w-[24px] h-[160px] block cursor-pointer border border-border-soft mx-auto'
      }
    />
  );
}
