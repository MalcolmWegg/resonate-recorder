import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TwoProgramsCard } from '../components/settings/TwoProgramsCard';
import * as ipc from '../ipc/twoPrograms';

describe('recorder and window apart', () => {
  afterEach(() => vi.restoreAllMocks());

  it('is off, can be turned on, and says from when on', async () => {
    vi.spyOn(ipc, 'cmdGetTwoPrograms').mockResolvedValue({ running: false, wanted: false });
    const set = vi
      .spyOn(ipc, 'cmdSetTwoPrograms')
      .mockImplementation(async (wanted) => ({ running: false, wanted }));
    render(<TwoProgramsCard />);
    const key = await screen.findByRole('switch', { name: 'Recorder and window apart' });
    expect(key).not.toBeChecked();
    expect(screen.queryByRole('status')).toBeNull();
    fireEvent.click(key);
    expect(await screen.findByRole('status')).toHaveTextContent('ON FROM THE NEXT START OF THE APP');
    expect(set).toHaveBeenCalledWith(true);
    expect(key).toBeChecked();
  });

  it('stays as it was when the settings cannot be saved, and says so', async () => {
    vi.spyOn(ipc, 'cmdGetTwoPrograms').mockResolvedValue({ running: true, wanted: true });
    vi.spyOn(ipc, 'cmdSetTwoPrograms').mockRejectedValue('the drive is full');
    render(<TwoProgramsCard />);
    const key = await screen.findByRole('switch', { name: 'Recorder and window apart' });
    fireEvent.click(key);
    expect(await screen.findByRole('alert')).toHaveTextContent('the drive is full');
    expect(key).toBeChecked();
  });
});
