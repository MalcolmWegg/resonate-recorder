import { useEffect, useRef, useState } from 'react';
import { getLatestMeterFrame } from '../../ipc/meterBus';

/**
 * Screen 4: Real-Time FFT Spectrum Analyzer + Scrolling Waterfall Spectrogram (Section 6).
 */
export function SpectrumCanvas() {
  const [mode, setMode] = useState<'both' | 'fft' | 'waterfall'>('both');
  const fftRef = useRef<HTMLCanvasElement | null>(null);
  const wfRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    let rafId = 0;
    const render = () => {
      const bins = getLatestMeterFrame().spectrumBins;
      if (fftRef.current && (mode === 'both' || mode === 'fft')) {
        const c = fftRef.current;
        const ctx = c.getContext('2d');
        if (ctx) {
          ctx.fillStyle = '#0E0E0E';
          ctx.fillRect(0, 0, c.width, c.height);
          const barW = c.width / bins.length;
          for (let i = 0; i < bins.length; i += 1) {
            const norm = Math.max(0, Math.min(1, (bins[i] + 84) / 80));
            const bh = norm * c.height;
            ctx.fillStyle = norm > 0.78 ? '#FF2A2A' : norm > 0.55 ? '#FFB000' : '#00E5FF';
            ctx.fillRect(i * barW, c.height - bh, Math.max(1, barW - 1), bh);
          }
        }
      }
      if (wfRef.current && (mode === 'both' || mode === 'waterfall')) {
        const c = wfRef.current;
        const ctx = c.getContext('2d');
        if (ctx) {
          ctx.drawImage(c, 0, 0, c.width, c.height - 2, 0, 2, c.width, c.height - 2);
          const colW = c.width / bins.length;
          for (let i = 0; i < bins.length; i += 1) {
            const norm = Math.max(0, Math.min(1, (bins[i] + 84) / 80));
            const r = Math.round(norm > 0.6 ? 255 : norm * 140);
            const g = Math.round(norm > 0.8 ? 80 : norm * 220);
            const b = Math.round(norm < 0.5 ? 60 + norm * 320 : 40);
            ctx.fillStyle = `rgb(${r},${g},${b})`;
            ctx.fillRect(i * colW, 0, Math.ceil(colW), 2);
          }
        }
      }
      rafId = window.requestAnimationFrame(render);
    };
    rafId = window.requestAnimationFrame(render);
    return () => window.cancelAnimationFrame(rafId);
  }, [mode]);

  return (
    <div className="bg-bg-panel border border-border-hard p-2.5 flex flex-col gap-2">
      <div className="flex items-center justify-between">
        <span className="font-mono text-xs font-bold uppercase text-border-active">
          REAL-TIME FFT SPECTRUM & WATERFALL SPECTROGRAM (20Hz–20kHz)
        </span>
        <div className="flex gap-1">
          {(['both', 'fft', 'waterfall'] as const).map((m) => (
            <button
              key={m}
              type="button"
              onClick={() => setMode(m)}
              className={`hw-key px-2 py-1 text-[10px] font-mono ${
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
          width={640}
          height={130}
          className="w-full h-[130px] border border-border-soft block"
        />
      )}
      {(mode === 'both' || mode === 'waterfall') && (
        <canvas
          ref={wfRef}
          width={640}
          height={130}
          className="w-full h-[130px] border border-border-soft block bg-[#0A0A0A]"
        />
      )}
    </div>
  );
}
