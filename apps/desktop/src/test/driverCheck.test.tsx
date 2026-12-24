import { fireEvent, render, screen } from '@testing-library/react';
import { act } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DriverCheckPanel } from '../components/reports/DriverCheckPanel';
import * as ipc from '../ipc/driverCheck';
import type { DriverVerdict } from '../ipc/driverCheck';
import { useDriverCheckStore } from '../stores/driverCheckStore';
import { useTransportStore } from '../stores/transportStore';

const FINE: DriverVerdict = { secs: 60, longestUs: 210, eventsLost: 0, culprits: [] };
const WIFI: DriverVerdict = {
  secs: 60,
  longestUs: 1800,
  eventsLost: 0,
  culprits: [
    {
      driver: 'Netwtw10.sys',
      whose: 'Wi-Fi',
      longestUs: 1800,
      overLimit: 4,
      advice: 'Switch Wi-Fi off while recording.',
    },
    { driver: 'odd.sys', whose: '', longestUs: 600, overLimit: 1, advice: 'Look the file name up.' },
  ],
};

/** A measurement that starts and ends when the test says so. */
function measurement() {
  let begin = (_secs: number) => {};
  let end = (_v: DriverVerdict) => {};
  let fail = (_why: string) => {};
  const measure = vi.spyOn(ipc, 'cmdMeasureDrivers').mockImplementation((started) => {
    begin = started;
    return new Promise((resolve, reject) => {
      end = resolve;
      fail = reject;
    });
  });
  return {
    measure,
    begin: () => act(() => begin(60)),
    end: (v: DriverVerdict) => act(async () => end(v)),
    fail: (why: string) => act(async () => fail(why)),
  };
}

const key = (name: string | RegExp) => screen.getByRole('button', { name });

describe('FIND WHAT STUTTERS', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(ipc, 'canCheckDrivers').mockReturnValue(true);
    useTransportStore.setState({ transport: 'idle' });
    useDriverCheckStore.setState({ phase: 'idle', endsAt: 0, verdict: null, problem: null });
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    useTransportStore.setState({ transport: 'idle' });
  });

  it('is not there where Windows is not', () => {
    vi.mocked(ipc.canCheckDrivers).mockRestore();
    const { container } = render(<DriverCheckPanel />);
    expect(container).toBeEmptyDOMElement();
  });

  it('cannot be started while recording', () => {
    const m = measurement();
    useTransportStore.setState({ transport: 'recording' });
    render(<DriverCheckPanel />);
    expect(key('NOT WHILE RECORDING')).toBeDisabled();
    fireEvent.click(key('NOT WHILE RECORDING'));
    expect(m.measure).not.toHaveBeenCalled();
  });

  it('counts down once Windows has said yes, and lists the worst first', async () => {
    const m = measurement();
    render(<DriverCheckPanel />);
    fireEvent.click(key('FIND WHAT STUTTERS'));
    expect(key('WAITING FOR WINDOWS…')).toBeDisabled();
    expect(screen.queryByRole('button', { name: 'Stop measuring' })).toBeNull();
    m.begin();
    expect(key('MEASURING, 60 S LEFT')).toBeDisabled();
    act(() => void vi.advanceTimersByTime(20_000));
    expect(key('MEASURING, 40 S LEFT')).toBeInTheDocument();
    act(() => void vi.advanceTimersByTime(41_000));
    expect(key('READING THE RESULT…')).toBeInTheDocument();
    await m.end(WIFI);
    const rows = screen.getAllByRole('listitem');
    expect(rows[0]).toHaveTextContent(
      'Longest block 1.8 ms by Netwtw10.sys (Wi-Fi), 4 times 0.5 ms or longer.Switch Wi-Fi off while recording.',
    );
    expect(rows[1]).toHaveTextContent('0.6 ms by odd.sys, once 0.5 ms or longer.');
    expect(key('FIND WHAT STUTTERS')).toBeEnabled();
  });

  it('stops on STOP and shows what it has', async () => {
    const m = measurement();
    const stop = vi.spyOn(ipc, 'cmdStopMeasuringDrivers').mockResolvedValue(null);
    render(<DriverCheckPanel />);
    fireEvent.click(key('FIND WHAT STUTTERS'));
    m.begin();
    fireEvent.click(key('Stop measuring'));
    expect(stop).toHaveBeenCalledOnce();
    expect(screen.queryByRole('button', { name: 'Stop measuring' })).toBeNull();
    await m.end({ ...FINE, secs: 12, eventsLost: 3 });
    expect(screen.getByRole('status')).toHaveTextContent('The drivers are fine. Longest block in 12 s: 0.2 ms.');
    expect(screen.getByRole('status')).toHaveTextContent('Measure again');
  });

  it('says so when Windows was told no, and can be tried again', async () => {
    const m = measurement();
    render(<DriverCheckPanel />);
    fireEvent.click(key('FIND WHAT STUTTERS'));
    await m.fail('Windows was not given permission. Nothing was measured');
    expect(screen.getByRole('alert')).toHaveTextContent('Windows was not given permission. Nothing was measured.');
    expect(screen.queryByRole('status')).toBeNull();
    expect(key('FIND WHAT STUTTERS')).toBeEnabled();
  });
});
