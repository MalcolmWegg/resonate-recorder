import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { TimecodeDisplay } from '../components/hero/TimecodeDisplay';
import { AutoRollRow } from '../components/timecode/AutoRollRow';
import * as ipc from '../ipc/commands';
import * as client from '../ipc/daemonClient';
import type { FullStateSnapshot } from '../ipc/types';
import { useTcStore } from '../stores/tcStore';

const answer = (autoRoll: string) => ({ autoRoll }) as unknown as FullStateSnapshot;

describe('AUTO-ROLL', () => {
  beforeEach(() => {
    vi.spyOn(client, 'isTauriRuntime').mockReturnValue(true);
    useTcStore.setState({ autoRoll: 'off', error: null });
  });
  afterEach(() => vi.restoreAllMocks());

  it('is switched by its key and shows what the backend says, not what was asked for', async () => {
    const call = vi.spyOn(ipc, 'cmdSetAutoRoll').mockResolvedValue(answer('runs_already'));
    render(<AutoRollRow />);
    await act(async () => void fireEvent.click(screen.getByRole('button', { name: 'AUTO-ROLL OFF' })));
    expect(call).toHaveBeenCalledWith(true);
    expect(screen.getByRole('button', { name: 'AUTO-ROLL ON' }).getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByText(/Timecode is running already/)).toBeTruthy();
    call.mockResolvedValue(answer('off'));
    await act(async () => void fireEvent.click(screen.getByRole('button', { name: 'AUTO-ROLL ON' })));
    expect(call).toHaveBeenLastCalledWith(false);
    expect(screen.getByRole('button', { name: 'AUTO-ROLL OFF' })).toBeTruthy();
  });

  it('stands beside the timecode whenever it is on', () => {
    render(<TimecodeDisplay />);
    expect(screen.queryByTestId('auto-roll-badge')).toBeNull();
    for (const [phase, text] of [
      ['armed', 'AUTO-ROLL ARMED'],
      ['no_input', 'AUTO-ROLL: NO LTC'],
      ['rolling', 'AUTO-ROLL'],
      ['by_hand', 'REC BY HAND'],
    ] as const) {
      act(() => useTcStore.setState({ autoRoll: phase }));
      expect(screen.getByTestId('auto-roll-badge').textContent).toBe(text);
    }
  });
});
