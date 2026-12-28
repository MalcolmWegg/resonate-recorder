import { act, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { TimecodeDisplay } from '../components/hero/TimecodeDisplay';
import { CanvasMeter } from '../components/meters/CanvasMeter';
import { MixerFaderStrip } from '../components/mixer/MixerFaderStrip';
import { SpectrumCanvas } from '../components/reports/SpectrumCanvas';
import { getLatestMeterFrame, publishMeterFrame } from '../ipc/meterBus';
import { writeStyle, writeText } from '../ipc/paint';
import type { MeterFrame } from '../ipc/types';
import { useLayoutStore } from '../stores/layoutStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

const first = getLatestMeterFrame();
const all = <T,>(v: T) => Array.from({ length: 16 }, () => v);
const frame = (over: Partial<MeterFrame> = {}) =>
  publishMeterFrame({ ...first, peaksDbfs: all(-30), peakHoldDbfs: all(-20), spectrumBins: Array.from({ length: 64 }, () => -96), ...over });

let rects = 0;
let strokes = 0;
let now = 0;
let next: FrameRequestCallback | null = null;
let hasContext = true;
const realContext = HTMLCanvasElement.prototype.getContext;

/** The next picture of the screen. */
const tick = (ms = 16) => {
  now += ms;
  const run = next;
  next = null;
  act(() => run?.(now));
};
const drawn = (f: () => void) => {
  const before = rects;
  f();
  return rects - before;
};

beforeEach(() => {
  [rects, strokes, now, next, hasContext] = [0, 0, 100_000, null, true];
  vi.spyOn(performance, 'now').mockImplementation(() => now);
  vi.spyOn(window, 'requestAnimationFrame').mockImplementation((f) => {
    next = f;
    return 1;
  });
  vi.spyOn(window, 'cancelAnimationFrame').mockImplementation(() => (next = null));
  const ctx = new Proxy({} as Record<string, unknown>, {
    get: (t, k) => {
      if (k === 'fillRect') return () => (rects += 1);
      if (k === 'stroke') return () => (strokes += 1);
      if (k === 'createLinearGradient') return () => ({ addColorStop: () => undefined });
      if (k === 'createImageData') return (w: number, h: number) => ({ data: new Uint8ClampedArray(w * h * 4) });
      return t[k as string] ?? (() => undefined);
    },
    set: () => true,
  });
  HTMLCanvasElement.prototype.getContext = (() => (hasContext ? ctx : null)) as unknown as HTMLCanvasElement['getContext'];
  useLayoutStore.setState({ showRmsOverlay: false });
  frame();
});
afterEach(() => {
  vi.restoreAllMocks();
  HTMLCanvasElement.prototype.getContext = realContext;
  publishMeterFrame(first);
});

describe('a meter draws when something is to be seen, and only then', () => {
  const show = () => {
    const shown = render(<CanvasMeter channelIndex={0} orientation="horizontal" armed />);
    tick();
    tick();
    return shown;
  };

  it('stands still while the level does', () => {
    show();
    expect(drawn(() => tick())).toBe(0);
    frame({ peaksDbfs: all(-30.01) });
    expect(drawn(() => tick()), 'less than a pixel').toBe(0);
    frame({ peaksDbfs: all(-28) });
    expect(drawn(() => tick()), 'on the very next picture').toBeGreaterThan(0);
    frame({ peaksDbfs: all(-28), peakHoldDbfs: all(-15) });
    expect(drawn(() => tick()), 'the peak hold line').toBeGreaterThan(0);
    expect(drawn(() => tick())).toBe(0);
  });

  it('blinks when clipped, twice a second', () => {
    show();
    frame({ clipped: all(true) });
    let times = 0;
    for (let i = 0; i < 100; i += 1) if (drawn(() => tick(10)) > 0) times += 1;
    // Lit, dark, lit; once more at the most because of the look every two seconds.
    expect(times).toBeGreaterThanOrEqual(2);
    expect(times).toBeLessThanOrEqual(4);
  });

  it('follows the RMS setting and the arm key', () => {
    const { rerender } = show();
    frame({ rmsDbfs: all(-30) });
    expect(drawn(() => tick())).toBe(0);
    useLayoutStore.setState({ showRmsOverlay: true });
    expect(drawn(() => tick())).toBeGreaterThan(0);
    rerender(<CanvasMeter channelIndex={0} orientation="horizontal" armed={false} />);
    expect(drawn(() => tick())).toBeGreaterThan(0);
  });

  it('draws again what may be lost', () => {
    const { container } = show();
    const canvas = container.querySelector('canvas')!;
    expect(drawn(() => tick())).toBe(0);
    document.dispatchEvent(new Event('visibilitychange'));
    expect(drawn(() => tick()), 'hidden and shown').toBeGreaterThan(0);
    canvas.dispatchEvent(new Event('contextrestored'));
    expect(drawn(() => tick()), 'the graphics card came back').toBeGreaterThan(0);
    window.devicePixelRatio = 2;
    expect(drawn(() => tick()), 'another scale').toBeGreaterThan(0);
    expect(canvas.width).toBe(640);
    window.devicePixelRatio = 1;
    tick();
    hasContext = false;
    frame({ peaksDbfs: all(-5) });
    tick();
    hasContext = true;
    expect(drawn(() => tick()), 'it could not draw before').toBeGreaterThan(0);
    expect(drawn(() => tick(2100)), 'for any other reason, within two seconds').toBeGreaterThan(0);
  });

  it('one that is broken does not stop the others', () => {
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
    render(<CanvasMeter channelIndex={0} orientation="horizontal" armed />);
    const { container } = render(<CanvasMeter channelIndex={1} orientation="horizontal" armed />);
    tick();
    const broken = document.querySelector('canvas')!;
    broken.getContext = () => {
      throw new Error('broken');
    };
    expect(container.querySelector('canvas')).not.toBe(broken);
    frame({ peaksDbfs: all(-3) });
    expect(drawn(() => tick())).toBeGreaterThan(0);
  });
});

it('the spectrum stands still in silence and moves with a sound', () => {
  render(<SpectrumCanvas />);
  for (let i = 0; i < 20; i += 1) tick();
  const still = strokes;
  for (let i = 0; i < 20; i += 1) tick();
  expect(strokes - still).toBe(0);
  frame({ spectrumBins: Array.from({ length: 64 }, () => -20) });
  tick();
  expect(strokes - still).toBeGreaterThan(0);
});

describe('texts', () => {
  const changes = (el: Node, f: () => void) => {
    const seen = new MutationObserver(() => undefined);
    seen.observe(el, { subtree: true, childList: true, characterData: true, attributes: true });
    f();
    return seen.takeRecords().length;
  };

  it('are written when they differ, into the same piece of text', () => {
    const { container } = render(<TimecodeDisplay />);
    act(() => frame({ timecode: '01:00:00:01' }));
    const text = screen.getByTestId('hero-timecode').firstChild;
    expect(changes(container, () => act(() => frame({ timecode: '01:00:00:01' })))).toBe(0);
    expect(changes(container, () => act(() => frame({ timecode: '01:00:00:02' })))).toBe(1);
    expect(screen.getByTestId('hero-timecode')).toHaveTextContent('01:00:00:02');
    expect(screen.getByTestId('hero-timecode').firstChild).toBe(text);
  });

  it('also in the mixer, with its bars', () => {
    const { container } = render(<MixerFaderStrip track={useTracksStore.getState().tracks[0]} />);
    now += 40;
    act(() => frame({ peaksDbfs: all(-13.37) }));
    now += 40;
    expect(changes(container, () => act(() => frame({ peaksDbfs: all(-13.37) })))).toBe(0);
    now += 40;
    expect(changes(container, () => act(() => frame({ peaksDbfs: all(-1) })))).toBeGreaterThan(1);
  });

  it('an empty or mixed element is written as a whole', () => {
    const el = document.createElement('div');
    writeText(el, 'a');
    expect(el.textContent).toBe('a');
    el.append('b');
    writeText(el, 'c');
    expect(el.textContent).toBe('c');
    writeStyle(el, 'backgroundColor', '#FF2A2A');
    expect(changes(el, () => writeStyle(el, 'backgroundColor', '#FF2A2A'))).toBe(0);
    writeStyle(el, 'backgroundColor', '');
    expect(el.style.backgroundColor).toBe('');
  });
});

it('one broken reader of the meters does not keep them from the timecode', () => {
  vi.spyOn(console, 'error').mockImplementation(() => undefined);
  // The strip reads the clip lamps; without them it fails.
  render(<MixerFaderStrip track={useTracksStore.getState().tracks[0]} />);
  render(<TimecodeDisplay />);
  now += 40;
  act(() => frame({ timecode: '02:00:00:00', clipped: undefined as unknown as boolean[] }));
  expect(screen.getByTestId('hero-timecode')).toHaveTextContent('02:00:00:00');
});

it('taking away a message that is not there wakes nobody', () => {
  const told = vi.fn();
  const stop = useTransportStore.subscribe(told);
  useTransportStore.getState().dismissBanner('NOT_THERE');
  stop();
  expect(told).not.toHaveBeenCalled();
});
