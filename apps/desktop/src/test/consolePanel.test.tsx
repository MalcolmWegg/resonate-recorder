import { act, fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { MixingStationPage } from '../components/settings/MixingStationTab';
import type { Bridges, ConsoleSettings } from '../ipc/bridges';
import { showConsoleColors } from '../stores/consoleColors';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

const usual: ConsoleSettings = {
  on: true, address: '127.0.0.1', names: true, colors: true, port: null, firstOutput: 1, first: 1,
  deadLines: true, changes: true, followSolo: false, talkSlate: false,
  recGroup: 0, circleGroup: 0, falseGroup: 0, wildGroup: 0,
};
const state = (connected: boolean, settings: Partial<ConsoleSettings> = {}, keys: unknown[] = []) =>
  ({
    settings: { console: { ...usual, ...settings } },
    status: {
      console: {
        health: { connected, problem: connected ? null : 'does not answer', heard: null },
        model: 'Avantis', inputs: 96, named: 12, keys,
        ports: connected ? [{ id: 1, name: 'SLink', outputs: 128 }, { id: 3, name: 'I/O Port 1', outputs: 128 }] : [],
        patch: [
          { input: 3, track: 'ANNA', channel: 20, name: 'ANNA' },
          { input: 4, track: 'BOOM 2', channel: null, name: '' },
        ],
      },
    },
  }) as unknown as Bridges;

const show = (s: Bridges, change = vi.fn(), takeNames = vi.fn()) => {
  const page = (now: Bridges) => <MixingStationPage state={now} change={change} takeNames={takeNames} />;
  const { rerender } = render(page(s));
  return { change, takeNames, now: (next: Bridges) => rerender(page(next)) };
};
const type = (name: string, value: string) => {
  const field = screen.getByRole('textbox', { name });
  fireEvent.change(field, { target: { value } });
  fireEvent.blur(field);
};
const colorOf = (i: number) => useTracksStore.getState().tracks[i].customColor;

describe('the console', () => {
  beforeEach(() => {
    localStorage.clear();
    useTransportStore.setState({ transport: 'idle' } as never);
  });

  it('has a switch for each thing it does', () => {
    const { change } = show(state(true));
    const switches: Array<[string, Partial<ConsoleSettings>]> = [
      ['MIXING STATION', { on: false }],
      ['TAKE THE NAMES FROM THE CONSOLE', { names: false }],
      ['TAKE THE COLOURS FROM THE CONSOLE', { colors: false }],
      ['DEAD LINE WARNING', { deadLines: false }],
      ['CONSOLE CHANGES IN THE TAKE NOTES', { changes: false }],
      ['HEADPHONES FOLLOW THE CONSOLE', { followSolo: true }],
      ['TALKBACK KEY OPENS THE SLATE MIC', { talkSlate: true }],
    ];
    for (const [name, part] of switches) {
      fireEvent.click(screen.getByRole('switch', { name }));
      expect(change).toHaveBeenLastCalledWith(part);
    }
    expect(screen.getAllByRole('switch')).toHaveLength(switches.length);
  });

  it('replaces typed names only after a second press, and never in a take', () => {
    const { takeNames } = show(state(true));
    expect(screen.getByText('Avantis · 96 INPUTS · 12 WITH A NAME')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'TAKE ALL NAMES' }));
    expect(takeNames).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'YES, REPLACE THEM' }));
    expect(takeNames).toHaveBeenCalledTimes(1);
    act(() => useTransportStore.setState({ transport: 'recording' } as never));
    expect((screen.getByRole('button', { name: 'TAKE ALL NAMES' }) as HTMLButtonElement).disabled).toBe(true);
  });

  it('says why it is not connected, and takes a channel only when it is one', () => {
    const { change } = show(state(false, { port: 3 }));
    expect(screen.getByRole('alert').textContent).toBe('does not answer');
    expect(screen.queryByRole('button', { name: 'TAKE ALL NAMES' })).toBeNull();
    expect(screen.queryByRole('list', { name: 'PATCH' })).toBeNull();
    // The chosen port stays chosen while the console is away.
    const ports = screen.getByRole('combobox', { name: 'WHAT GOES TO THE RECORDER' }) as HTMLSelectElement;
    expect(ports.value).toBe('3');
    type('INPUT 1 IS OUTPUT NUMBER', '0');
    expect(change).not.toHaveBeenCalled();
    type('INPUT 1 IS OUTPUT NUMBER', '33');
    expect(change).toHaveBeenCalledWith({ firstOutput: 33 });
  });

  it('reads the patch of a port, and shows what comes in where', () => {
    const { change, now } = show(state(true));
    type('INPUT 1 IS CONSOLE CHANNEL', '17');
    expect(change).toHaveBeenCalledWith({ first: 17 });
    const ports = screen.getByRole('combobox', { name: 'WHAT GOES TO THE RECORDER' });
    fireEvent.change(ports, { target: { value: '3' } });
    expect(change).toHaveBeenLastCalledWith({ port: 3 });
    now(state(true, { port: 3 }));
    const patch = screen.getByRole('list', { name: 'PATCH' }).textContent;
    expect(patch).toContain('IN 3 · ANNACH 20 ANNA');
    expect(patch).toContain('IN 4 · BOOM 2NO CHANNEL');
    fireEvent.change(ports, { target: { value: '' } });
    expect(change).toHaveBeenLastCalledWith({ port: null });
  });

  it('takes mute groups as keys, each for one key, and says why a key does nothing', () => {
    const { change, now } = show(state(true));
    fireEvent.change(screen.getByRole('combobox', { name: 'REC IS THE KEY OF' }), { target: { value: '8' } });
    expect(change).toHaveBeenCalledWith({ recGroup: 8 });
    now(state(true, { recGroup: 8, wildGroup: 7 }, [
      { key: 'rec', group: 8, problem: null },
      { key: 'wild', group: 7, problem: 'One channel is in mute group 7.' },
    ]));
    expect(screen.getByText('● REC KEY READY')).toBeTruthy();
    expect(screen.queryByText('● WILD KEY READY')).toBeNull();
    expect(screen.getByRole('alert').textContent).toContain('One channel');
    const circle = screen.getByRole('combobox', { name: 'CIRCLE IS THE KEY OF' });
    const closed = [...circle.querySelectorAll('option')].filter((o) => o.disabled).map((o) => o.value);
    expect(closed).toEqual(['7', '8']);
  });

  it('colours a track as on the console, until a colour is picked here', () => {
    useTracksStore.getState().setTrackColor(2, undefined);
    showConsoleColors([{ track: 2, color: '#FF1744' }]);
    expect(colorOf(2)).toBe('#FF1744');
    showConsoleColors([{ track: 2, color: '#00C853' }]);
    expect(colorOf(2)).toBe('#00C853');
    showConsoleColors([]);
    expect(colorOf(2)).toBe('#00C853');
    useTracksStore.getState().setTrackColor(2, '#777777');
    showConsoleColors([{ track: 2, color: '#FF1744' }]);
    expect(colorOf(2)).toBe('#777777');
  });
});
