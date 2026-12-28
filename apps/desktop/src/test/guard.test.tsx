import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import { Guard, WindowGuard } from '../components/common/Guard';
import * as bridge from '../ipc/daemonClient';
import { page, pageAgainNow, timesAgain, waitFor } from '../ipc/pageAgain';
import { describeError, forgetWindowErrors, noteWindowError, watchForErrors } from '../ipc/windowErrors';
import { useLayoutStore } from '../stores/layoutStore';
import type { TrackRadio } from '../ipc/bridges';
import { useRadioStore } from '../stores/radioStore';
import { useTakesStore } from '../stores/takesStore';
import { useTracksStore } from '../stores/tracksStore';

const reload = vi.fn();
/** React tells the page of every fault too, and jsdom would print each. */
const quiet = (e: Event) => e.preventDefault();
let told: string[];
let refuse: boolean;

beforeEach(() => {
  vi.useFakeTimers();
  window.addEventListener('error', quiet);
  vi.setSystemTime(1_800_000_000_000);
  vi.spyOn(console, 'error').mockImplementation(() => undefined);
  reload.mockReset();
  page.reload = reload;
  window.sessionStorage.clear();
  forgetWindowErrors();
  [told, refuse] = [[], false];
  vi.spyOn(bridge, 'invokeBridge').mockImplementation((async (cmd: string, args?: { message: string }) => {
    if (refuse) throw new Error(`Command ${cmd} not found`);
    told.push(args ? `${cmd} ${args.message}` : cmd);
    return null;
  }) as typeof bridge.invokeBridge);
});
afterEach(() => {
  pageAgainNow();
  window.removeEventListener('error', quiet);
  vi.useRealTimers();
  vi.restoreAllMocks();
});

let broken = true;
function Broken() {
  if (broken) throw new TypeError("undefined is not an object (evaluating 'a.b')");
  return <p>all is well</p>;
}

describe('a part of the window that cannot be drawn', () => {
  beforeEach(() => {
    broken = true;
    useLayoutStore.setState({ activeView: 'cart', takeBrowserOpen: true, guestLocked: false });
  });

  it('says so in its place and can be shown again', () => {
    render(
      <>
        <Guard name="TAKES">
          <Broken />
        </Guard>
        <p>the rest</p>
      </>,
    );
    expect(screen.getByRole('alert')).toHaveTextContent('TAKES CANNOT BE SHOWN');
    expect(screen.getByText('the rest')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'SHOW AGAIN' }));
    expect(screen.getByRole('alert')).toBeInTheDocument();
    broken = false;
    fireEvent.click(screen.getByRole('button', { name: 'SHOW AGAIN' }));
    expect(screen.getByText('all is well')).toBeInTheDocument();
    expect(told[0]).toMatch(/^note_window_error drawing TAKES: TypeError: undefined is not an object/);
  });

  it('leaves REC, STOP and the timecode there, in the real app', () => {
    const good = useTracksStore.getState().tracks;
    render(<App />);
    // The list of tracks itself is broken: tracks, takes and the checks need it.
    act(() => useTracksStore.setState({ tracks: null as unknown as typeof good }));
    expect(screen.getAllByRole('alert').map((a) => a.textContent)).toContainEqual(expect.stringContaining('TRACKS CANNOT BE SHOWN'));
    expect(screen.getByRole('button', { name: 'Record' })).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Stop' })).toBeEnabled();
    expect(screen.getByTestId('hero-timecode')).toBeInTheDocument();
    act(() => useTracksStore.setState({ tracks: good }));
    screen.getAllByRole('button', { name: 'SHOW AGAIN' }).forEach((b) => fireEvent.click(b));
    expect(screen.queryByText(/CANNOT BE SHOWN/)).toBeNull();
  });

  it('is guarded in the pop-out too', () => {
    const good = useTracksStore.getState().tracks;
    window.history.pushState({}, '', '?popout=sides');
    render(<App />);
    expect(screen.queryByRole('button', { name: 'Record' })).toBeNull();
    act(() => useTakesStore.setState({ takes: null as unknown as [] }));
    expect(screen.getByRole('alert')).toHaveTextContent('SIDES CANNOT BE SHOWN');
    window.history.pushState({}, '', '/');
    act(() => {
      useTakesStore.setState({ takes: [] });
      useTracksStore.setState({ tracks: good });
    });
  });

  it('one track that is broken leaves the other tracks', () => {
    render(<App />);
    act(() => useRadioStore.setState({ byTrack: { 2: { frequencyMhz: 'x' } as unknown as TrackRadio } }));
    expect(screen.getByText('TRACK 3 CANNOT BE SHOWN.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Arm Track 1' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Arm Track 3' })).toBeNull();
    act(() => useRadioStore.setState({ byTrack: {} }));
  });
});

describe('a fault that leaves nothing', () => {
  it('starts the page again, at once at first and then slower, and never stops trying', () => {
    expect([1, 2, 3, 4, 9, 40].map(waitFor)).toEqual([200, 200, 200, 4000, 9000, 15000]);
    broken = true;
    for (let n = 1; n <= 5; n += 1) {
      const shown = render(
        <WindowGuard>
          <Broken />
        </WindowGuard>,
      );
      expect(screen.getByRole('alert')).toHaveTextContent('STARTS AGAIN BY ITSELF');
      expect(reload).toHaveBeenCalledTimes(n - 1);
      act(() => void vi.advanceTimersByTime(waitFor(n) - 1));
      expect(reload).toHaveBeenCalledTimes(n - 1);
      act(() => void vi.advanceTimersByTime(1));
      expect(reload).toHaveBeenCalledTimes(n);
      shown.unmount();
    }
    expect(timesAgain()).toBe(5);
    vi.advanceTimersByTime(61_000);
    expect(timesAgain(), 'long ago').toBe(0);
  });

  it('while it waits, the take can be stopped', async () => {
    window.sessionStorage.setItem('rr.pageAgain', JSON.stringify([1, 2, 3, 4].map((s) => Date.now() - s * 1000)));
    broken = true;
    render(
      <WindowGuard>
        <Broken />
      </WindowGuard>,
    );
    fireEvent.click(screen.getByRole('button', { name: '■ STOP THE TAKE' }));
    await act(async () => undefined);
    expect(told).toContain('stop_record');
    expect(screen.getByRole('status')).toHaveTextContent('STOP was given');
    fireEvent.click(screen.getByRole('button', { name: 'START IT AGAIN NOW' }));
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('what cannot be counted is slow from the start', () => {
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    broken = true;
    render(
      <WindowGuard>
        <Broken />
      </WindowGuard>,
    );
    vi.advanceTimersByTime(14_000);
    expect(reload).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1_000);
    expect(reload).toHaveBeenCalledTimes(1);
  });
});

describe('the start of the page', () => {
  const start = async () => {
    document.body.innerHTML = '<div id="root"></div>';
    vi.resetModules();
    const again = await import('../ipc/pageAgain');
    again.page.reload = reload;
    await import('../main');
    await vi.waitFor(() => expect(document.getElementById('root')!.textContent).not.toBe(''));
    return { text: document.getElementById('root')!.textContent, again };
  };
  afterEach(() => {
    vi.doUnmock('../App');
    vi.doUnmock('../stores/kept');
    document.body.innerHTML = '';
  });

  it('is not an empty window when the app cannot be loaded', async () => {
    vi.doMock('../App', () => {
      throw new Error('not there');
    });
    const { text, again } = await start();
    expect(text).toContain('STARTS AGAIN BY ITSELF');
    act(() => void vi.advanceTimersByTime(300));
    expect(reload).toHaveBeenCalledTimes(1);
    again.pageAgainNow();
  });

  it('is not an empty window when what is kept cannot be read, and does without it after a while', async () => {
    const loadKept = vi.fn().mockRejectedValue(new Error('no'));
    vi.doMock('../stores/kept', () => ({ loadKept }));
    window.sessionStorage.setItem('rr.pageAgain', JSON.stringify([1, 2, 3, 4].map((s) => Date.now() - s * 1000)));
    const { text, again } = await start();
    expect(loadKept).toHaveBeenCalledWith(true);
    expect(text).toContain('STARTS AGAIN BY ITSELF');
    again.pageAgainNow();
  });
});

describe('a window that does without what is kept', () => {
  const kept = async (without: boolean) => {
    vi.resetModules();
    (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = { transformCallback: () => 1, invoke: async () => 1 };
    const saved: unknown[] = [];
    const now = await import('../ipc/daemonClient');
    vi.spyOn(now, 'invokeBridge').mockImplementation((async (cmd: string, args: unknown) => {
      if (cmd === 'get_window_items') return { rev: 7, items: { 'rr.theme': 'sun' }, firstTime: false };
      saved.push(args);
      return true;
    }) as typeof now.invokeBridge);
    const k = await import('../stores/kept');
    await k.loadKept(without);
    return { ...k, saved };
  };
  afterEach(() => {
    delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
  });

  it('has the defaults and leaves alone what is kept', async () => {
    const usual = await kept(false);
    expect(usual.readKept('rr.theme')).toBe('sun');
    expect(usual.isWithoutKept()).toBe(false);
    usual.keep('rr.theme', 'dark');
    vi.advanceTimersByTime(1000);
    expect(usual.saved).toHaveLength(1);

    const plain = await kept(true);
    expect(plain.isWithoutKept()).toBe(true);
    expect(plain.readKept('rr.theme')).toBeNull();
    plain.keep('rr.theme', 'dark');
    expect(plain.readKept('rr.theme')).toBe('dark');
    vi.advanceTimersByTime(1000);
    plain.flushKept();
    expect(plain.saved, 'nothing is written over it').toHaveLength(0);
  });
});

describe('the note of a fault', () => {
  it('has the kind and the place, and nothing of the show', () => {
    const err = new Error('cannot open /Volumes/BIG_SHOW/14A_T03.WAV');
    err.stack = 'Error: cannot open /Volumes/BIG_SHOW/14A_T03.WAV\n at x (tauri://localhost/assets/index-Ab_1.js:12:345)\n at y (tauri://localhost/assets/App-2.js:6:7)';
    expect(describeError(err)).toBe('Error: text not kept at index-Ab_1.js:12:345 < App-2.js:6:7');
    let parse: unknown;
    try {
      JSON.parse('BIG_SHOW');
    } catch (e) {
      parse = e;
    }
    for (const e of [parse, 'BIG_SHOW was refused', { name: 'BIG_SHOW' }, null, undefined]) expect(describeError(e)).not.toContain('BIG_SHOW');
    expect(describeError(new TypeError('x is not a function'))).toContain('x is not a function');
    expect(describeError(new Error('Minified React error #31; visit https://react.dev?args[]=BIG_SHOW'))).toMatch(/^Error: React #31( at |$)/);
  });

  it('is sent once a minute, and a recorder that does not know it is no fault', async () => {
    const e = new TypeError('a is not a function');
    noteWindowError('here', e);
    noteWindowError('here', e);
    expect(told).toHaveLength(1);
    vi.advanceTimersByTime(61_000);
    noteWindowError('here', e);
    expect(told).toHaveLength(2);
    for (let n = 0; n < 50; n += 1) noteWindowError(`place ${n}`, e);
    expect(told.length).toBeLessThanOrEqual(22);
    refuse = true;
    vi.advanceTimersByTime(61_000);
    expect(() => noteWindowError('here', e)).not.toThrow();
    await act(async () => undefined);
  });

  it('is made of what nobody has caught', () => {
    watchForErrors();
    window.dispatchEvent(new ErrorEvent('error', { message: 'x', error: new TypeError('x is not a function') }));
    window.dispatchEvent(new ErrorEvent('error', { message: 'ResizeObserver loop completed with undelivered notifications.' }));
    window.dispatchEvent(Object.assign(new Event('unhandledrejection'), { reason: 'BIG_SHOW' }));
    expect(told).toHaveLength(2);
    expect(told.join()).toContain('x is not a function');
    expect(told.join()).not.toContain('BIG_SHOW');
  });
});
