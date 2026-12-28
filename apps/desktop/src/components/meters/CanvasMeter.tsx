import { useEffect, useRef } from 'react';
import { getLatestMeterFrame } from '../../ipc/meterBus';
import { onEveryFrame } from '../../ipc/paint';
import { clearClipsAction } from '../../stores/actions';
import { useLayoutStore } from '../../stores/layoutStore';
import { drawMeter, meterPicture, samePicture, type MeterPicture } from './meterPicture';

interface CanvasMeterProps {
  channelIndex: number;
  orientation: 'horizontal' | 'vertical';
  armed: boolean;
  /** `input` = a hardware input of the interface, patched or not (no peak hold, no clip latch). */
  source?: 'track' | 'input';
}

/**
 * Isolated 60fps HiDPI HTML5 Canvas Peak/RMS/2s-Peak-Hold/Clip-Latch meter.
 * Uses ResizeObserver + devicePixelRatio so bars and 1px ticks stay razor-sharp
 * at any Windows DPI or monitor width with zero React re-renders at 60Hz.
 * It looks at every frame and draws when something is to be seen differently.
 */
export function CanvasMeter({ channelIndex, orientation, armed, source = 'track' }: CanvasMeterProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const lying = orientation === 'horizontal';
    const track = source === 'track';
    let w = lying ? 320 : 24;
    let h = lying ? 18 : 160;
    let dpr = 1;
    /** What is on the canvas now. `null` = it has to be drawn. */
    let shown: MeterPicture | null = null;

    const syncSize = () => {
      const rect = canvas.getBoundingClientRect();
      w = Math.max(16, Math.round(rect.width || (lying ? 320 : 24)));
      h = Math.max(12, Math.round(rect.height || (lying ? 18 : 160)));
      dpr = Math.min(3, window.devicePixelRatio || 1);
      const targetW = Math.round(w * dpr);
      const targetH = Math.round(h * dpr);
      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }
      // Another size empties the canvas.
      shown = null;
    };
    const forget = () => {
      shown = null;
    };

    syncSize();
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(syncSize) : null;
    ro?.observe(canvas);
    canvas.addEventListener('contextrestored', forget);

    const stop = onEveryFrame((now, again) => {
      // Another screen or scale: the size in CSS pixels may be the same.
      if (dpr !== Math.min(3, window.devicePixelRatio || 1)) syncSize();
      const frame = getLatestMeterFrame();
      const peak = (track ? frame.peaksDbfs : frame.inputPeaksDbfs)?.[channelIndex] ?? -60;
      const picture = meterPicture(
        {
          peak,
          rms: track ? (frame.rmsDbfs[channelIndex] ?? -60) : -60,
          hold: track ? (frame.peakHoldDbfs[channelIndex] ?? -60) : -60,
          clip: track ? (frame.clipped[channelIndex] ?? false) : peak >= -0.5,
          armed,
          showRms: useLayoutStore.getState().showRmsOverlay,
        },
        w,
        h,
        lying,
        now,
      );
      if (!again && samePicture(shown, picture)) return;
      const ctx = canvas.getContext('2d');
      if (!ctx) return;
      drawMeter(ctx, picture, dpr);
      shown = picture;
    });
    return () => {
      ro?.disconnect();
      canvas.removeEventListener('contextrestored', forget);
      stop();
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
