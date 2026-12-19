/**
 * Real-time browser/WebView2 audio synthesizer & file player for Show Playback
 * (Q16/Q101 50 Hz accented Beat-1 Thumper, Earwig Click, and Q100/Q103 Sample Pads).
 */

let sharedCtx: AudioContext | null = null;
const padObjectUrls = new Map<number, string>();
const padAudioEls = new Map<number, HTMLAudioElement>();

function getAudioContext(): AudioContext | null {
  if (typeof window === 'undefined') return null;
  const Ctor =
    window.AudioContext ||
    (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!Ctor) return null;
  if (!sharedCtx || sharedCtx.state === 'closed') {
    sharedCtx = new Ctor();
  }
  if (sharedCtx.state === 'suspended') {
    void sharedCtx.resume().catch(() => null);
  }
  return sharedCtx;
}

/** Fire a 50 Hz (configurable 30-70 Hz) sine burst; Beat 1 is accented. */
export function playThumperPulse(hz: number, isBeatOne: boolean): void {
  try {
    const ctx = getAudioContext();
    if (!ctx) return;
    const now = ctx.currentTime;
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = 'sine';
    osc.frequency.setValueAtTime(Math.max(30, Math.min(70, hz)), now);
    const amp = isBeatOne ? 0.35 : 0.18;
    gain.gain.setValueAtTime(0.001, now);
    gain.gain.linearRampToValueAtTime(amp, now + 0.008);
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.13);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(now);
    osc.stop(now + 0.14);
  } catch {
    // ignore headless/JSDOM environments
  }
}

/** Fire a crisp Earwig/PA metronome click; Beat 1 is higher-pitched. */
export function playClickPulse(isBeatOne: boolean): void {
  try {
    const ctx = getAudioContext();
    if (!ctx) return;
    const now = ctx.currentTime;
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = 'triangle';
    osc.frequency.setValueAtTime(isBeatOne ? 1600 : 1000, now);
    gain.gain.setValueAtTime(isBeatOne ? 0.2 : 0.12, now);
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.03);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(now);
    osc.stop(now + 0.035);
  } catch {
    // ignore headless/JSDOM environments
  }
}

/** Register a dropped/browsed local audio File for a Sample Pad. */
export function registerSamplePadFile(padId: number, file: File): void {
  if (typeof URL === 'undefined' || typeof URL.createObjectURL !== 'function') return;
  const prev = padObjectUrls.get(padId);
  if (prev) URL.revokeObjectURL(prev);
  const url = URL.createObjectURL(file);
  padObjectUrls.set(padId, url);
}

/** Trigger real audio for a Sample Pad (loaded WAV/MP3/FLAC if present, else clean synth cue). */
export function triggerSamplePadAudio(padId: number, loop: boolean): void {
  try {
    const existing = padAudioEls.get(padId);
    if (existing && !existing.paused) {
      existing.pause();
      existing.currentTime = 0;
      return;
    }
    const url = padObjectUrls.get(padId);
    if (url && typeof Audio !== 'undefined') {
      const audio = new Audio(url);
      audio.loop = loop;
      padAudioEls.set(padId, audio);
      void audio.play().catch(() => null);
      return;
    }
    const ctx = getAudioContext();
    if (!ctx) return;
    const now = ctx.currentTime;
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = 'sine';
    osc.frequency.setValueAtTime(320 + padId * 65, now);
    gain.gain.setValueAtTime(0.14, now);
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.18);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(now);
    osc.stop(now + 0.2);
  } catch {
    // ignore headless/JSDOM environments
  }
}
