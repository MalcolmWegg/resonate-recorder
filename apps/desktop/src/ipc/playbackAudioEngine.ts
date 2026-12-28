/**
 * Real-time browser/WebView2 audio synthesizer & file player for Show Playback
 * (Q16/Q101 50 Hz accented Beat-1 Thumper, Earwig Click, and Q100/Q103 Sample Pads).
 */

import { beatOnCart, forgetOnCart, give, playOnCart, playsOnCart, stopOnCart } from './cartSound';
import { songsOnCart } from '../stores/playToStore';

let sharedCtx: AudioContext | null = null;
const padObjectUrls = new Map<number, string>();
const padAudioEls = new Map<number, HTMLAudioElement>();
const padFiles = new Map<number, Blob>();

const padName = (padId: number) => `pad-${padId}`;

function handOverPad(padId: number, file: Blob): Promise<number> {
  return give(padName(padId), file, async () => {
    const ctx = getAudioContext();
    if (!ctx) throw new Error('this window cannot unpack it');
    return ctx.decodeAudioData(await file.arrayBuffer());
  });
}

export function getAudioContext(): AudioContext | null {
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
  if (songsOnCart()) return beatOnCart(hz, isBeatOne);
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
  if (songsOnCart()) return beatOnCart(null, isBeatOne);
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
export function registerSamplePadFile(padId: number, file: Blob): void {
  if (typeof URL === 'undefined' || typeof URL.createObjectURL !== 'function') return;
  const prev = padObjectUrls.get(padId);
  if (prev) URL.revokeObjectURL(prev);
  const url = URL.createObjectURL(file);
  padObjectUrls.set(padId, url);
  padFiles.set(padId, file);
  if (songsOnCart()) void handOverPad(padId, file).catch(() => undefined);
}

/** The pad is empty again. */
export function forgetSamplePad(padId: number): void {
  padAudioEls.get(padId)?.pause();
  padAudioEls.delete(padId);
  const url = padObjectUrls.get(padId);
  if (url) URL.revokeObjectURL(url);
  padObjectUrls.delete(padId);
  padFiles.delete(padId);
  forgetOnCart(padName(padId));
}

/** True when a real audio file has been loaded onto this pad. */
export function padHasAudio(padId: number): boolean {
  return padObjectUrls.has(padId);
}

/**
 * Toggle a loaded Sample Pad. Returns true when the pad is now playing. Empty pads make no
 * sound (no placeholder beep). `onEnded` fires when a one-shot finishes on its own.
 */
export function triggerSamplePadAudio(padId: number, loop: boolean, onEnded?: () => void): boolean {
  if (playsOnCart(padName(padId))) {
    stopOnCart(padName(padId));
    return false;
  }
  const file = padFiles.get(padId);
  if (songsOnCart() && file) {
    const all = loop ? { a: 0, b: Infinity } : null;
    const secs = handOverPad(padId, file);
    playOnCart(padName(padId), secs, { loop: all, onEnded });
    return true;
  }
  try {
    const existing = padAudioEls.get(padId);
    if (existing && !existing.paused) {
      existing.pause();
      existing.currentTime = 0;
      return false;
    }
    const url = padObjectUrls.get(padId);
    if (!url || typeof Audio === 'undefined') return false;
    const audio = new Audio(url);
    audio.loop = loop;
    if (onEnded) audio.addEventListener('ended', onEnded);
    padAudioEls.set(padId, audio);
    void audio.play().catch(() => onEnded?.());
    return true;
  } catch {
    return false;
  }
}

/** Stop every pad (PANIC / STOP ALL). */
export function stopAllSamplePads(): void {
  for (const padId of padFiles.keys()) stopOnCart(padName(padId));
  for (const audio of padAudioEls.values()) {
    audio.pause();
    audio.currentTime = 0;
  }
}
