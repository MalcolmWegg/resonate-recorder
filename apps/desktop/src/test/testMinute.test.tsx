import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { TestMinute } from '../components/reports/TestMinute';
import type { TestMinuteState } from '../ipc/types';

const now: { state: TestMinuteState; refuse: string | null } = vi.hoisted(() => ({
  state: { running: false, secs: 0, ofSecs: 0, ended: null, report: null },
  refuse: null,
}));

vi.mock('../ipc/commands', () => ({
  cmdGetTestMinute: async () => now.state,
  cmdStartTestMinute: async () => {
    if (now.refuse) throw new Error(now.refuse);
    now.state = { running: true, secs: 0, ofSecs: 60, ended: null, report: null };
    return now.state;
  },
  cmdStopTestMinute: async () => {
    now.state = { ...now.state, running: false, ended: 'The test was stopped' };
    return now.state;
  },
}));

const settle = (ms = 0) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));
const press = async (name: string) => {
  fireEvent.click(screen.getByRole('button', { name }));
  await settle();
};
const item = (label: string, status: 'Pass' | 'Warn' | 'Fail') => ({ id: label, label, status, detail: 'x', remediation: 'do this' });

describe('the one-minute test', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    now.state = { running: false, secs: 0, ofSecs: 0, ended: null, report: null };
    now.refuse = null;
  });
  afterEach(() => vi.useRealTimers());

  it('counts, and says at the end what would not have held', async () => {
    render(<TestMinute />);
    await settle();
    await press('RUN ONE-MINUTE TEST');
    now.state = { ...now.state, secs: 23 };
    await settle(1000);
    expect(screen.getByRole('status')).toHaveTextContent('TESTING 23 / 60 s');
    const items = [item('Sound input', 'Pass'), item('Free memory', 'Warn'), item('Backup drive', 'Fail')];
    now.state = { ...now.state, running: false, report: { overall: 'Fail', items } };
    await settle(1000);
    expect(screen.getByRole('status')).toHaveTextContent('NOT READY: Backup drive');
    expect(screen.getAllByText('→ do this')).toHaveLength(2);
    await press('HIDE TEST');
    expect(screen.queryByText('→ do this')).toBeNull();
  });

  it('is ready, or ready with something to look at', async () => {
    now.state = { ...now.state, report: { overall: 'Pass', items: [item('Sound input', 'Pass')] } };
    const { unmount } = render(<TestMinute />);
    await settle();
    expect(screen.getByRole('status')).toHaveTextContent(/^READY$/);
    unmount();
    now.state = { ...now.state, report: { overall: 'Warn', items: [item('Free memory', 'Warn')] } };
    render(<TestMinute />);
    await settle();
    expect(screen.getByRole('status')).toHaveTextContent('READY, BUT LOOK AT: Free memory');
  });

  it('can be stopped, and says why it does not start', async () => {
    render(<TestMinute />);
    await settle();
    await press('RUN ONE-MINUTE TEST');
    await press('STOP TEST');
    expect(screen.getByRole('status')).toHaveTextContent('NO RESULT: The test was stopped');
    now.refuse = 'A take is rolling';
    await press('RUN ONE-MINUTE TEST');
    expect(screen.getByRole('alert')).toHaveTextContent('A take is rolling');
  });
});
