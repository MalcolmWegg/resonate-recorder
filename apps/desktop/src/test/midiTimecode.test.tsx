import { act, fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { MidiTimecodeRow } from '../components/timecode/MidiTimecodeRow';
import type { Bridges, BridgeSettings } from '../ipc/bridges';

const quiet = { connected: false, problem: null, heard: null };
let recorder: Bridges;
let refuse: string | null = null;

vi.mock('../ipc/daemonClient', () => ({
  invokeBridge: vi.fn((cmd: string, args?: Record<string, unknown>) => {
    if (cmd === 'set_bridges') {
      if (refuse) return Promise.reject(refuse);
      recorder = { ...recorder, settings: args?.settings as BridgeSettings };
    }
    return Promise.resolve(recorder);
  }),
}));

const settle = () => act(async () => { await Promise.resolve(); });

describe('timecode over MIDI', () => {
  beforeEach(() => {
    refuse = null;
    recorder = {
      settings: { mtc: { on: false, input: null }, midi: { on: false } },
      status: { mtc: { ...quiet, connected: true, heard: '10:00:00:04 at 25' } },
      midiInputs: ['Desk MIDI 1'],
    } as unknown as Bridges;
  });

  it('is off, and turned on it asks for the port and shows what comes', async () => {
    render(<MidiTimecodeRow />);
    await settle();
    expect(screen.queryByLabelText('COMES FROM')).toBeNull();
    fireEvent.click(screen.getByRole('switch', { name: 'Timecode over MIDI' }));
    await settle();
    expect(recorder.settings.mtc).toEqual({ on: true, input: null });
    fireEvent.change(screen.getByLabelText('COMES FROM'), { target: { value: 'Desk MIDI 1' } });
    await settle();
    expect(recorder.settings).toEqual({ mtc: { on: true, input: 'Desk MIDI 1' }, midi: { on: false } });
    expect(screen.getByText(/10:00:00:04 at 25/)).toBeInTheDocument();
  });

  it('says why it cannot change now', async () => {
    refuse = 'Live-Roll Lock: timecode cannot change while recording';
    render(<MidiTimecodeRow />);
    await settle();
    fireEvent.click(screen.getByRole('switch', { name: 'Timecode over MIDI' }));
    await settle();
    expect(screen.getByRole('alert')).toHaveTextContent('Live-Roll Lock');
  });
});
