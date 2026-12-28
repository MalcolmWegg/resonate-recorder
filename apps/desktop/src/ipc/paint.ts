/**
 * Writing to the page past React, for everything that follows the meters. Each write makes the
 * window draw again, so nothing is written that is there already.
 */

import { noteWindowError } from './windowErrors';

type StyleName = 'width' | 'height' | 'bottom' | 'opacity' | 'color' | 'backgroundColor';

/** The browser gives a style back in its own spelling, so what was asked for is kept here. */
const written = new WeakMap<HTMLElement, Partial<Record<StyleName, string>>>();

export function writeText(el: HTMLElement | null, text: string): void {
  if (!el) return;
  const node = el.firstChild;
  if (node?.nodeType === Node.TEXT_NODE && !node.nextSibling) {
    // The same piece of text goes on: cheaper than a new one.
    if (node.nodeValue !== text) node.nodeValue = text;
  } else if (el.textContent !== text) {
    el.textContent = text;
  }
}

export function writeStyle(el: HTMLElement | null, name: StyleName, value: string): void {
  if (!el) return;
  const all = written.get(el) ?? {};
  if (all[name] === value) return;
  written.set(el, { ...all, [name]: value });
  el.style[name] = value;
}

/** 0..1 as a length. Two decimals: far below a pixel on any screen. */
export function percent(norm: number): string {
  return `${Number((norm * 100).toFixed(2))}%`;
}

/** `lost`: the window was away. `maybe`: just to be sure, every two seconds. */
type Again = false | 'lost' | 'maybe';
type Painter = (nowMs: number, again: Again) => void;

/** So often everything is drawn although nothing has changed, in case a picture was lost. */
const AGAIN_MS = 2000;

const painters = new Set<Painter>();
let frameId = 0;
let lastAgain = -AGAIN_MS;
let lost = false;

function onFrame(): void {
  frameId = window.requestAnimationFrame(onFrame);
  const now = performance.now();
  const again: Again = lost ? 'lost' : now - lastAgain >= AGAIN_MS && 'maybe';
  if (again) lastAgain = now;
  lost = false;
  for (const paint of painters) {
    try {
      paint(now, again);
    } catch (err) {
      // One broken meter must not stop the others.
      noteWindowError('drawing a meter', err);
    }
  }
}

function toBeSure(): void {
  lastAgain = -AGAIN_MS;
}

function drawAgain(): void {
  lost = true;
}

/**
 * Asks `paint` on every picture of the screen, all of them in one go. It draws only what looks
 * different; with `again` it must draw: the window may have lost what was there.
 */
export function onEveryFrame(paint: Painter): () => void {
  if (painters.size === 0) {
    frameId = window.requestAnimationFrame(onFrame);
    window.addEventListener('pageshow', drawAgain);
    window.addEventListener('focus', toBeSure);
    document.addEventListener('visibilitychange', drawAgain);
  }
  painters.add(paint);
  return () => {
    painters.delete(paint);
    if (painters.size > 0) return;
    window.cancelAnimationFrame(frameId);
    window.removeEventListener('pageshow', drawAgain);
    window.removeEventListener('focus', toBeSure);
    document.removeEventListener('visibilitychange', drawAgain);
  };
}
