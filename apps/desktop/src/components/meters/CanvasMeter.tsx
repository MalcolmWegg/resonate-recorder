import { useEffect, useRef } from 'react';
import { broadcastScaleNorm, getLatestMeterFrame } from '../../ipc/meterBus';
import { clearClipsAction } from '../../stores/actions';

interface CanvasMeterProps {
  channelIndex: number;
  orientation: 'horizontal' | 'vertical';
  armed: boolean;
}

const TICKS_DBFS = [-48, -36, -24, -20, -12, -6, -3];

/**
 * Isolated 60fps HTML5 Canvas Peak/RMS/2s-Peak-Hold/Clip-Latch meter.
 * Reads directly from meterBus via requestAnimationFrame — zero React re-renders at 60Hz.
 */
export function CanvasMeter({ channelIndex, orientation, armed }: CanvasMeterProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    let rafId = 0;

    const draw = () => {
      const canvas = canvasRef.current;
      if (canvas) {
        const ctx = canvas.getContext('2d');
        if (ctx) {
          const w = canvas.width;
          const h = canvas.height;
          const frame = getLatestMeterFrame();
          const peak = frame.peaksDbfs[channelIndex] ?? -60;
          const rms = frame.rmsDbfs[channelIndex] ?? -60;
          const hold = frame.peakHoldDbfs[channelIndex] ?? -60;
          const clip = frame.clipped[channelIndex] ?? false;

          const peakN = broadcastScaleNorm(peak);
          const rmsN = broadcastScaleNorm(rms);
          const holdN = broadcastScaleNorm(hold);
          const warnStart = broadcastScaleNorm(-12);
          const hotStart = broadcastScaleNorm(-3);

          ctx.fillStyle = '#141414';
          ctx.fillRect(0, 0, w, h);

          if (orientation === 'horizontal') {
            const clipW = 10;
            const barW = Math.max(10, w - clipW - 2);
            const drawSeg = (from: number, to: number, color: string, y: number, bh: number) => {
              if (to <= from) return;
              ctx.fillStyle = color;
              ctx.fillRect(from * barW, y, (to - from) * barW, bh);
            };

            const alpha = armed ? '' : '66';
            drawSeg(0, Math.min(peakN, warnStart), `#00C853${alpha}`, 2, h - 4);
            drawSeg(warnStart, Math.min(peakN, hotStart), `#FFB000${alpha}`, 2, h - 4);
            drawSeg(hotStart, peakN, `#FF2A2A${alpha}`, 2, h - 4);

            // RMS cyan center strip
            ctx.fillStyle = armed ? '#00E5FF' : '#00E5FF66';
            ctx.fillRect(0, Math.floor(h / 2) - 1, rmsN * barW, 2);

            // Scale tick grid (-20 dBFS highlighted)
            for (const db of TICKS_DBFS) {
              const tx = Math.round(broadcastScaleNorm(db) * barW);
              ctx.fillStyle = db === -20 ? 'rgba(255,255,255,0.45)' : 'rgba(255,255,255,0.14)';
              ctx.fillRect(tx, 0, 1, h);
            }

            // 2s Peak hold line
            const hx = Math.min(barW - 2, Math.max(0, Math.round(holdN * barW)));
            ctx.fillStyle = '#FFFFFF';
            ctx.fillRect(hx, 1, 2, h - 2);

            // Blinking red clip latch (> -0.5 dBFS)
            const blinkOn = Math.floor(performance.now() / 500) % 2 === 0;
            ctx.fillStyle = clip ? (blinkOn ? '#FF2A2A' : '#7A1515') : '#242424';
            ctx.fillRect(w - clipW, 1, clipW - 1, h - 2);
          } else {
            const clipH = 10;
            const barH = Math.max(10, h - clipH - 2);
            const yOf = (norm: number) => clipH + 2 + (1 - norm) * barH;
            const drawV = (from: number, to: number, color: string) => {
              if (to <= from) return;
              ctx.fillStyle = color;
              const yTop = yOf(to);
              const yBot = yOf(from);
              ctx.fillRect(2, yTop, w - 4, Math.max(1, yBot - yTop));
            };
            drawV(0, Math.min(peakN, warnStart), '#00C853');
            drawV(warnStart, Math.min(peakN, hotStart), '#FFB000');
            drawV(hotStart, peakN, '#FF2A2A');

            ctx.fillStyle = '#00E5FF';
            ctx.fillRect(Math.floor(w / 2) - 1, yOf(rmsN), 2, barH * rmsN);

            ctx.fillStyle = '#FFFFFF';
            ctx.fillRect(1, yOf(holdN), w - 2, 2);

            const blinkOn = Math.floor(performance.now() / 500) % 2 === 0;
            ctx.fillStyle = clip ? (blinkOn ? '#FF2A2A' : '#7A1515') : '#242424';
            ctx.fillRect(1, 1, w - 2, clipH - 1);
          }
        }
      }
      rafId = window.requestAnimationFrame(draw);
    };

    rafId = window.requestAnimationFrame(draw);
    return () => window.cancelAnimationFrame(rafId);
  }, [channelIndex, orientation, armed]);

  return (
    <canvas
      ref={canvasRef}
      width={orientation === 'horizontal' ? 320 : 24}
      height={orientation === 'horizontal' ? 18 : 160}
      onClick={() => clearClipsAction(channelIndex)}
      title="Peak / RMS (-20 dBFS ref, 2s peak hold). Click to clear clip latch."
      className={
        orientation === 'horizontal'
          ? 'w-full h-[18px] block cursor-pointer border border-border-soft'
          : 'w-[24px] h-[160px] block cursor-pointer border border-border-soft mx-auto'
      }
    />
  );
}
