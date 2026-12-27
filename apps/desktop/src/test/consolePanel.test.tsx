import { act, fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ConsolePanel } from '../components/settings/ConsolePanel';
import type { Bridges } from '../ipc/bridges';
import { showConsoleColors } from '../stores/consoleColors';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

const state = (connected: boolean) =>
  ({
    settings: { console: { on: true, address: '127.0.0.1', first: 1 } },
    status: {
      console: {
        health: { connected, problem: connected ? null : 'does not answer', heard: null },
        model: 'Avantis', inputs: 96, named: 12,
      },
    },
  }) as unknown as Bridges;

const colorOf = (i: number) => useTracksStore.getState().tracks[i].customColor;

describe('the console', () => {
  beforeEach(() => {
    localStorage.clear();
    useTransportStore.setState({ transport: 'idle' } as never);
  });

  it('replaces typed names only after a second press, and never in a take', () => {
    const takeNames = vi.fn();
    render(<ConsolePanel state={state(true)} change={vi.fn()} takeNames={takeNames} />);
    expect(screen.getByText('Avantis · 96 INPUTS · 12 WITH A NAME')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'TAKE ALL NAMES' }));
    expect(takeNames).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'YES, REPLACE THEM' }));
    expect(takeNames).toHaveBeenCalledTimes(1);
    act(() => useTransportStore.setState({ transport: 'recording' } as never));
    expect((screen.getByRole('button', { name: 'TAKE ALL NAMES' }) as HTMLButtonElement).disabled).toBe(true);
  });

  it('says why it is not connected, and takes a channel only when it is one', () => {
    const change = vi.fn();
    render(<ConsolePanel state={state(false)} change={change} takeNames={vi.fn()} />);
    expect(screen.getByRole('alert').textContent).toBe('does not answer');
    expect(screen.queryByRole('button', { name: 'TAKE ALL NAMES' })).toBeNull();
    const first = screen.getByRole('textbox', { name: 'INPUT 1 IS CONSOLE CHANNEL' });
    fireEvent.change(first, { target: { value: '0' } });
    fireEvent.blur(first);
    expect(change).not.toHaveBeenCalled();
    fireEvent.change(first, { target: { value: '33' } });
    fireEvent.blur(first);
    expect(change).toHaveBeenCalledWith({ first: 33 });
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
