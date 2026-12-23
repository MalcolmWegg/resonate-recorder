import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { TimecodeDisplay } from '../components/hero/TimecodeDisplay';
import { digitsFrom, formatTc, formatUb, popDigit, pushDigit } from '../components/timecode/tcEntry';
import { TimecodePanel } from '../components/timecode/TimecodePanel';
import * as commands from '../ipc/commands';
import { getLatestMeterFrame, publishMeterFrame } from '../ipc/meterBus';
import { DEFAULT_UBITS, useTcStore } from '../stores/tcStore';
import { useTransportStore } from '../stores/transportStore';

describe('timecode entry', () => {
  it('fills from the right and formats', () => {
    let v = '00000000';
    for (const k of '10203') v = pushDigit(v, k);
    expect(formatTc(v, false)).toBe('00:01:02:03');
    expect(formatTc(popDigit(v), true)).toBe('00:00:10;20');
    expect(formatUb('DEADBEEF')).toBe('DE AD BE EF');
    expect(digitsFrom('01:02:03;04', 8, false)).toBe('01020304');
    expect(digitsFrom('de ad', 8, true)).toBe('0000DEAD');
    expect(digitsFrom('xyz', 8, true)).toBeNull();
    expect(digitsFrom('123456789', 8, false)).toBeNull();
  });
});

describe('timecode panel', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    useTcStore.setState({ panelOpen: false, mode: 'follow_ltc', ubits: DEFAULT_UBITS, status: '', error: null });
    useTransportStore.setState({ transport: 'idle', fps: '29.97 DF' });
  });

  const open = () => {
    render(
      <>
        <TimecodeDisplay />
        <TimecodePanel />
      </>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Timecode settings' }));
  };

  it('opens from the big readout and sends typed timecode', () => {
    const act = vi.spyOn(commands, 'cmdTcAction').mockResolvedValue(null);
    open();
    const field = screen.getByLabelText('Custom timecode');
    for (const k of '10000000') fireEvent.keyDown(field, { key: k });
    fireEvent.click(screen.getByText('SET AND FREE RUN'));
    expect(act).toHaveBeenCalledWith({ kind: 'set', tc: '10:00:00;00' });
  });

  it('changes mode and custom user bits, and shows a refusal', async () => {
    const cfg = vi.spyOn(commands, 'cmdSetTcConfig').mockResolvedValue(null);
    useTcStore.setState({ ubits: { ...DEFAULT_UBITS, source: 'custom' } });
    open();
    fireEvent.click(screen.getByText('REC RUN'));
    expect(cfg).toHaveBeenLastCalledWith('rec_run', expect.objectContaining({ source: 'custom' }));
    const field = screen.getByLabelText('Custom user bits');
    for (const k of 'cafe') fireEvent.keyDown(field, { key: k });
    cfg.mockRejectedValueOnce('nope');
    fireEvent.click(screen.getByText('SET USER BITS'));
    expect(cfg).toHaveBeenLastCalledWith('follow_ltc', expect.objectContaining({ custom: '0000CAFE' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('nope');
  });

  it('counts the take at the rate it is recorded at', () => {
    // Project 96 kHz, but the interface runs at 48 kHz: 90 seconds are 4,320,000 samples.
    useTransportStore.setState({ transport: 'recording', sampleRate: 96_000 });
    render(<TimecodeDisplay />);
    const idle = getLatestMeterFrame();
    publishMeterFrame({ ...idle, framesRecorded: 4_320_000, recSampleRate: 48_000 });
    expect(screen.getByTestId('take-elapsed-timer')).toHaveTextContent('01:30');
    publishMeterFrame(idle);
    useTransportStore.setState({ sampleRate: 48_000 });
  });

  it('is locked while recording', () => {
    useTransportStore.setState({ transport: 'recording' });
    open();
    expect(screen.getByText('FREE RUN')).toBeDisabled();
    expect(screen.getByText('Locked while recording.')).toBeInTheDocument();
  });
});
