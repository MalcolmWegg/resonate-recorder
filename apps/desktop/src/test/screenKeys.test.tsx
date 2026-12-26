import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({ invoke }));

import { App } from '../App';
import { stripKind } from '../components/mixer/stripKind';
import { TemplatesCard } from '../components/settings/TemplatesCard';
import { SpaceCapRow } from '../components/settings/SpaceCapRow';
import { useHotkeys } from '../hooks/useHotkeys';
import { useUiScale } from '../hooks/useUiScale';
import { createInitialSnapshot } from '../ipc/virtualSim';
import { importResonateProfileJson, clearClipsAction } from '../stores/actions';
import { pressRestartDriver, useRestartHint } from '../stores/restartDriver';
import { FALSE_AGAIN_MS, pressFalseTake, useFalseHint } from '../stores/falsePress';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useLayoutStore } from '../stores/layoutStore';
import { stepScenePrev, useSlateStore } from '../stores/slateStore';
import { useStartupStore } from '../stores/startupStore';
import { useTakesStore } from '../stores/takesStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

const roll = (transport: 'recording' | 'idle') => act(() => useTransportStore.setState({ transport }));
const button = (name: string | RegExp) => screen.getByRole('button', { name });
const calls = (cmd: string) => invoke.mock.calls.filter(([c]) => c === cmd).map(([, args]) => args);

beforeEach(() => {
  window.localStorage.clear();
  invoke.mockReset();
  invoke.mockResolvedValue(undefined);
  useStartupStore.setState({ ready: true });
  useLayoutStore.setState({ activeView: 'cart', uiScale: 100, reportModalOpen: false, meterOrientation: 'horizontal' });
  useSlateStore.setState({ scene: '12B', take: 3, roll: 'S001', notes: '', wildArmed: false, keypadOpen: false });
  useTakesStore.setState({ takes: [] });
  useTracksStore.setState({ tracks: createInitialSnapshot().tracks });
  useIntelligenceStore.setState({ sidesDrawerOpen: false, sidesImportOpen: false });
  useTransportStore.setState({ transport: 'idle', recStartedAtMs: null });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  delete (window as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__;
});

describe('RESTART DRIVER', () => {
  const restarts = () => calls('restart_audio_driver').length;

  beforeEach(() => {
    window.__TAURI_INTERNALS__ = {};
  });

  it('takes one press when stopped and two in a take', async () => {
    pressRestartDriver();
    await waitFor(() => expect(restarts()).toBe(1));
    roll('recording');
    pressRestartDriver();
    expect(useRestartHint.getState().asking).toBe(true);
    pressRestartDriver();
    await waitFor(() => expect(restarts()).toBe(2));
    expect(useTransportStore.getState().transport).toBe('recording');
  });

  it('is on Ctrl+Shift+D, and a held key is one press', async () => {
    const { unmount } = renderHook(() => useHotkeys());
    for (const repeat of [false, true, true]) {
      fireEvent.keyDown(window, { key: 'D', ctrlKey: true, shiftKey: true, repeat });
    }
    await waitFor(() => expect(restarts()).toBe(1));
    unmount();
  });

  it('says why when there is nothing to restart', async () => {
    invoke.mockRejectedValue('No audio interface is open');
    pressRestartDriver();
    const shown = () => useTransportStore.getState().banners.map((b) => b.message).join();
    await waitFor(() => expect(shown()).toMatch(/not restarted: No audio interface/));
  });
});

describe('FALSE TAKE', () => {
  it('ends a take in progress only on the second press', () => {
    render(<App />);
    fireEvent.click(button('Record'));
    fireEvent.click(button('FALSE TAKE'));
    expect(useTransportStore.getState().transport).toBe('recording');
    expect(screen.getByText(/PRESS FALSE TAKE AGAIN/)).toBeInTheDocument();
    fireEvent.click(button('AGAIN: STOP + FALSE'));
    expect(useTransportStore.getState().transport).toBe('idle');
    expect(useTakesStore.getState().takes[0].falseTake).toBe(true);
  });

  it('forgets the first press after a while, and when the take ends', () => {
    vi.useFakeTimers();
    roll('recording');
    pressFalseTake();
    vi.advanceTimersByTime(FALSE_AGAIN_MS + 1);
    pressFalseTake();
    expect(useTransportStore.getState().transport).toBe('recording');
    roll('idle');
    expect(useFalseHint.getState().asking).toBe(false);
  });

  it('Ctrl+F asks too, and a held key is one press', () => {
    render(<App />);
    fireEvent.click(button('Record'));
    fireEvent.keyDown(window, { key: 'f', ctrlKey: true });
    fireEvent.keyDown(window, { key: 'f', ctrlKey: true, repeat: true });
    expect(useTransportStore.getState().transport).toBe('recording');
    fireEvent.keyDown(window, { key: 'f', ctrlKey: true });
    expect(useTransportStore.getState().transport).toBe('idle');
  });
});

describe('the slate', () => {
  it('cannot be touched while recording: the recorder refuses it', () => {
    render(<App />);
    const keys = ['Previous Scene', 'Edit Scene', 'Next Scene Letter', 'Next Scene Number', 'Previous Take', 'Edit Take', 'Next Take', 'WILD'];
    keys.forEach((k) => expect(button(k)).toBeEnabled());
    roll('recording');
    keys.forEach((k) => expect(button(k)).toBeDisabled());
    fireEvent.keyDown(window, { key: 'n', ctrlKey: true });
    fireEvent.keyDown(window, { key: 'w', ctrlKey: true });
    expect(useSlateStore.getState()).toMatchObject({ take: 3, wildArmed: false });
  });

  it('goes back one letter before it goes back a scene', () => {
    expect(['12B', '12A', '12', '1', '7AA', '7AB', '7BA'].map(stepScenePrev)).toEqual(['12A', '12', '11', '1', '7Z', '7AA', '7AZ']);
  });

  it('asks before a new roll', () => {
    render(<App />);
    fireEvent.click(button('NEW ROLL'));
    fireEvent.click(button('CANCEL'));
    expect(useSlateStore.getState().roll).toBe('S001');
    fireEvent.click(button('NEW ROLL'));
    fireEvent.click(button('START S002'));
    expect(useSlateStore.getState().roll).toBe('S002');
  });

  it('the notes field lets go of the keyboard on Enter', () => {
    render(<App />);
    for (const key of ['Enter', 'Escape']) {
      const field = screen.getByLabelText('Take Notes');
      field.focus();
      expect(field).toHaveFocus();
      fireEvent.keyDown(field, { key });
      expect(field).not.toHaveFocus();
    }
  });
});

describe('Esc', () => {
  it('closes the report window, and only the question on top of something', () => {
    render(<App />);
    act(() => useLayoutStore.getState().setReportModalOpen(true));
    fireEvent.click(button('NEW ROLL'));
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByText('Close roll S001?')).toBeNull();
    expect(useLayoutStore.getState().reportModalOpen).toBe(true);
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(useLayoutStore.getState().reportModalOpen).toBe(false);
  });
});

describe('questions before something is lost', () => {
  it('a template tells which names go', () => {
    const before = useTracksStore.getState().tracks.map((t) => t.name);
    useTracksStore.setState({ templates: [{ name: 'Show', trackNames: ['LEAD'] }] });
    render(<TemplatesCard />);
    fireEvent.click(button('LOAD: Show'));
    expect(screen.getByRole('dialog')).toHaveTextContent(before[0]);
    expect(useTracksStore.getState().tracks[0].name).toBe(before[0]);
    fireEvent.click(button('LOAD'));
    expect(useTracksStore.getState().tracks[0].name).toBe('LEAD');
  });

  it('a smaller cap that deletes tape asks, a larger one does not', () => {
    const onChange = vi.fn();
    const status = { usedGb: 30, maxGb: 50, segmentCount: 9 } as never;
    render(<SpaceCapRow maxGb={50} status={status} onChange={onChange} />);
    fireEvent.click(button('100 GB'));
    expect(onChange).toHaveBeenLastCalledWith(100);
    fireEvent.click(button('10 GB'));
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('dialog')).toHaveTextContent('20.0 GB');
    fireEvent.click(button('DELETE, KEEP 10 GB'));
    expect(onChange).toHaveBeenLastCalledWith(10);
  });
});

describe('small things that did nothing or the wrong thing', () => {
  it('UI SCALE zooms the window', async () => {
    window.__TAURI_INTERNALS__ = {};
    renderHook(useUiScale);
    act(() => useLayoutStore.getState().setUiScale(130));
    await waitFor(() => expect(calls('set_window_zoom')).toEqual([{ percent: 100 }, { percent: 130 }]));
  });

  it('one meter clears its own clip light', () => {
    window.__TAURI_INTERNALS__ = {};
    clearClipsAction(3);
    clearClipsAction();
    expect(calls('clear_all_clips')).toEqual([{ channel: 3 }, { channel: null }]);
  });

  it('a profile brings the meters along, and other JSON is refused', () => {
    expect(importResonateProfileJson('{"meterOrientation":"vertical"}')).toBe(true);
    expect(useLayoutStore.getState().meterOrientation).toBe('vertical');
    expect(importResonateProfileJson('{"name":"package","version":"1.0.0"}')).toBe(false);
    expect(importResonateProfileJson('[]')).toBe(false);
  });

  it('LAVS shows a lav that carries the name of a character', () => {
    const kind = (name: string, colorGroup: string) => stripKind({ name, colorGroup });
    expect([kind('ANNA', 'lav'), kind('BOOM 2', 'lav'), kind('REMIXER', 'aux'), kind('WIRELESS 1', 'aux')])
      .toEqual(['lavs', 'mix_boom', null, 'lavs']);
  });

  it('a finger can turn the trim down', () => {
    render(<App />);
    const trim = button('Trim Gain Track 1');
    const gain = () => useTracksStore.getState().tracks[0].gainDb;
    const start = gain();
    fireEvent.click(trim, { altKey: true });
    expect(gain()).toBe(start - 1);
    const down = new MouseEvent('pointerdown', { bubbles: true });
    Object.defineProperty(down, 'pointerType', { value: 'touch' });
    fireEvent(trim, down);
    fireEvent.click(trim);
    fireEvent.click(button('Trim down'));
    fireEvent.click(button('Trim down'));
    expect(gain()).toBe(start - 3);
    fireEvent.click(button('0 dB'));
    expect(gain()).toBe(0);
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByRole('button', { name: 'Trim down' })).toBeNull();
  });

  it('SIDES as a screen has no × that closes something else', () => {
    act(() => useLayoutStore.setState({ activeView: 'sides' }));
    render(<App />);
    expect(screen.queryByLabelText('Close Sides Drawer')).toBeNull();
  });

  it('INTERNET CHECK off stays off after a restart', async () => {
    const first = await import('../stores/runtimeStore');
    first.useRuntimeStore.getState().toggleUpdateCheck();
    vi.resetModules();
    const { useRuntimeStore } = await import('../stores/runtimeStore');
    expect(useRuntimeStore.getState().updateCheckEnabled).toBe(false);
    expect(useRuntimeStore.getState().updateStatus.status).toBe('disabled');
  });
});
