import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

const calls: Array<[string, unknown]> = [];
let state = { url: 'http://192.168.1.20:8787', pin: '246810', qrUri: '', running: true, viewWithoutPin: false, error: null };

vi.mock('../ipc/commands', () => ({
  cmdGetCompanionInfo: vi.fn(async () => state),
  cmdSetCompanionEnabled: vi.fn(async (enabled: boolean) => { calls.push(['enabled', enabled]); return state; }),
  cmdSetCompanionViewWithoutPin: vi.fn(async (enabled: boolean) => {
    calls.push(['view', enabled]);
    state = { ...state, viewWithoutPin: enabled };
    return state;
  }),
}));

import { CompanionControlCard } from '../components/settings/CompanionControlCard';

describe('LAN companion card', () => {
  it('turns view-without-PIN on and off and warns while it is on', async () => {
    render(<CompanionControlCard />);
    const sw = await screen.findByRole('switch', { name: 'View Sides Without PIN' });
    await waitFor(() => expect(sw).not.toBeDisabled());
    expect(sw).toHaveAttribute('aria-checked', 'false');
    expect(screen.queryByTestId('companion-view-warning')).toBeNull();

    fireEvent.click(sw);
    await waitFor(() => expect(sw).toHaveAttribute('aria-checked', 'true'));
    expect(screen.getByTestId('companion-view-warning').textContent).toContain('REC / STOP / slate still need the PIN');

    fireEvent.click(sw);
    await waitFor(() => expect(sw).toHaveAttribute('aria-checked', 'false'));
    expect(calls).toEqual([['view', true], ['view', false]]);
  });
});
