import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { BridgesCard } from '../components/settings/BridgesCard';
import type { Bridges, BridgeSettings } from '../ipc/bridges';
import { invokeBridge } from '../ipc/daemonClient';

const quiet = { connected: false, problem: null, heard: null };
let recorder: Bridges;
const calls: Array<[string, Record<string, unknown> | undefined]> = [];

vi.mock('../ipc/daemonClient', () => ({
  invokeBridge: vi.fn((cmd: string, args?: Record<string, unknown>) => {
    if (cmd !== 'get_bridges') calls.push([cmd, args]);
    if (cmd === 'set_bridges') recorder = { ...recorder, settings: args?.settings as BridgeSettings };
    if (cmd === 'learn_midi_key') {
      recorder = { ...recorder, status: { ...recorder.status, learning: args?.key as never } };
    }
    return Promise.resolve(recorder);
  }),
}));

const settle = () => act(async () => { await vi.advanceTimersByTimeAsync(1100); });

describe('cart bridges', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    calls.length = 0;
    recorder = {
      settings: {
        osc: { on: false, network: false, port: 9000, sendTo: '' },
        midi: { on: false, input: 'X-Touch', output: null, mackie: false, keys: [] },
        radio: { on: false, receivers: [] },
        console: { on: false, address: '127.0.0.1', names: true, colors: true, port: null, firstOutput: 1, first: 1, deadLines: true, changes: true, followSolo: false, talkSlate: false, recGroup: 0, circleGroup: 0, falseGroup: 0, wildGroup: 0 },
        mtc: { on: false, input: null },
        serial: { on: false, port: null, baud: 115200, pins: [{ pin: 'cts', key: 'record' }] },
      },
      status: { osc: quiet, midi: quiet, mtc: quiet, serial: quiet, radio: [], learning: null, console: { health: quiet, model: null, inputs: 0, named: 0, keys: [], ports: [], patch: [] } },
      midiInputs: ['nanoKONTROL2'],
      midiOutputs: [],
      serialPorts: ['COM3'],
      address: '192.168.1.5',
    };
  });
  afterEach(() => vi.useRealTimers());

  it('is all off, and turning one on tells the recorder', async () => {
    render(<BridgesCard />);
    await settle();
    for (const name of ['MIDI CONTROLLER', 'OSC', 'FOOTSWITCHES AND SERIAL']) {
      expect(screen.getByRole('switch', { name }).getAttribute('aria-checked')).toBe('false');
    }
    fireEvent.click(screen.getByRole('switch', { name: 'OSC' }));
    await settle();
    expect(calls.map((c) => c[0])).toEqual(['set_bridges']);
    expect(recorder.settings.osc.on).toBe(true);
    expect(screen.getByText('/resonate/record')).toBeTruthy();
    expect(screen.queryByText(/no password/)).toBeNull();
    fireEvent.click(screen.getByRole('switch', { name: 'OSC from the network' }));
    await settle();
    expect(screen.getByText(/no password/)).toBeTruthy();
    expect(screen.getByText(/192\.168\.1\.5:9000/)).toBeTruthy();
  });

  it('takes a port only when it is one, and only when it is finished', async () => {
    render(<BridgesCard />);
    await settle();
    const port = screen.getByRole('textbox', { name: 'PORT' });
    fireEvent.change(port, { target: { value: '80' } });
    expect(calls).toHaveLength(0);
    fireEvent.blur(port);
    expect(screen.getByRole('alert').textContent).toContain('1024');
    expect(calls).toHaveLength(0);
    fireEvent.change(port, { target: { value: '8001' } });
    fireEvent.keyDown(port, { key: 'Enter' });
    await settle();
    expect(recorder.settings.osc.port).toBe(8001);
  });

  it('keeps a controller that is not plugged in, says why, and teaches a button', async () => {
    recorder.settings.midi.on = true;
    recorder.status.midi = { ...quiet, problem: 'X-Touch is not plugged in' };
    render(<BridgesCard />);
    await settle();
    expect((screen.getByRole('combobox', { name: 'CONTROLLER' }) as HTMLSelectElement).value).toBe('X-Touch');
    expect(screen.getByRole('alert').textContent).toBe('X-Touch is not plugged in');
    fireEvent.click(screen.getByRole('button', { name: 'Teach REC' }));
    await settle();
    expect(calls).toEqual([['learn_midi_key', { key: 'record' }]]);
    expect(screen.getByRole('button', { name: 'Teach REC' }).textContent).toBe('PRESS THE BUTTON');
    recorder = {
      ...recorder,
      settings: { ...recorder.settings, midi: { ...recorder.settings.midi, keys: [{ on: { Note: { channel: 0, note: 60 } }, key: 'record' }] } },
      status: { ...recorder.status, learning: null },
    };
    await settle();
    expect(screen.getByRole('button', { name: 'Teach REC' }).textContent).toBe('NOTE 60 · CH 1');
    fireEvent.click(screen.getByRole('button', { name: 'Forget REC' }));
    expect(calls[1]).toEqual(['forget_midi_key', { key: 'record' }]);
  });

  it('does not fall back to what was, while an order is on its way', async () => {
    render(<BridgesCard />);
    await settle();
    let answer: (b: Bridges) => void = () => undefined;
    vi.mocked(invokeBridge).mockImplementationOnce(() => new Promise((done) => { answer = done as typeof answer; }));
    const osc = () => screen.getByRole('switch', { name: 'OSC' }).getAttribute('aria-checked');
    fireEvent.click(screen.getByRole('switch', { name: 'OSC' }));
    await settle();
    await settle();
    expect(osc()).toBe('true');
    recorder = { ...recorder, settings: { ...recorder.settings, osc: { ...recorder.settings.osc, on: true } } };
    await act(async () => answer(recorder));
    await settle();
    expect(osc()).toBe('true');
    recorder = { ...recorder, settings: { ...recorder.settings, osc: { ...recorder.settings.osc, on: false } } };
    await settle();
    expect(osc()).toBe('false');
  });

  it('gives a pin another job', async () => {
    recorder.settings.serial.on = true;
    render(<BridgesCard />);
    await settle();
    fireEvent.change(screen.getByRole('combobox', { name: 'CTS (PIN 8)' }), { target: { value: '' } });
    fireEvent.change(screen.getByRole('combobox', { name: 'RI (PIN 9)' }), { target: { value: 'slate' } });
    await settle();
    expect(recorder.settings.serial.pins).toEqual([{ pin: 'ri', key: 'slate' }]);
  });

  it('gives the channels of a receiver to tracks', async () => {
    recorder.settings.radio.on = true;
    render(<BridgesCard />);
    await settle();
    fireEvent.click(screen.getByRole('button', { name: 'ADD A RECEIVER' }));
    await settle();
    const field = screen.getByRole('textbox', { name: 'ADDRESS' });
    fireEvent.change(field, { target: { value: ' 10.0.0.9 ' } });
    fireEvent.blur(field);
    await settle();
    const mic = {
      name: 'ANNA', frequencyMhz: 540, rfDbm: -60, antennas: 'A', linked: true, batteryPercent: null,
      batteryBars: 3, batteryMinutes: 125, muted: null,
    };
    const radio = [{ health: { ...quiet, connected: true }, channels: { 2: mic } }];
    recorder = { ...recorder, status: { ...recorder.status, radio } };
    await settle();
    expect(screen.getByText('CH 2 · ANNA · -60 dBm · 3/5')).toBeTruthy();
    const pick = screen.getByRole('combobox', { name: 'Track of receiver 1 channel 2' });
    fireEvent.change(pick, { target: { value: '4' } });
    await settle();
    expect(recorder.settings.radio.receivers).toEqual([{ maker: 'shure', address: '10.0.0.9', tracks: [null, 4] }]);
  });
});
