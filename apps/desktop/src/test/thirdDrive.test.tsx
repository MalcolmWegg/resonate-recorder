import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ThirdDriveCard } from '../components/settings/ThirdDriveCard';
import { ThirdPill } from '../components/top-bar/ThirdPill';
import { BACKEND_BANNER_CODES } from '../ipc/backendBanners';
import * as commands from '../ipc/commands';
import * as ipc from '../ipc/third';
import type { ThirdDrive } from '../ipc/third';
import { useThirdStore } from '../stores/thirdStore';

const off: ThirdDrive = {
  state: 'OFF', dir: '', at: '', freeGb: 0, totalGb: 0, onIt: 0, waiting: 0, now: null, problems: [], sameDrive: false, said: null,
};
const nas: ThirdDrive = { ...off, state: 'READY', dir: 'N:\\Copies', at: 'N:\\Copies\\Show', freeGb: 900, totalGb: 4000, onIt: 7 };
const show = async (third: ThirdDrive) => {
  vi.spyOn(ipc, 'cmdGetThird').mockResolvedValue(third);
  await act(async () => void render(<><ThirdPill /><ThirdDriveCard /></>));
};
const key = (name: string) => screen.getByRole('button', { name });

describe('Third drive', () => {
  let order: ReturnType<typeof vi.spyOn>;
  beforeEach(() => {
    vi.restoreAllMocks();
    useThirdStore.setState({ third: null, refused: '' });
    order = vi.spyOn(ipc, 'cmdOrderThird').mockResolvedValue(null);
  });

  it('is off, shows no pill, and is used once a folder is chosen', async () => {
    await show(off);
    expect(screen.queryByTestId('third-pill')).toBeNull();
    expect(key('USE THIS FOLDER')).toHaveProperty('disabled', true);
    expect(screen.queryByRole('button', { name: 'STOP USING IT' })).toBeNull();
    vi.spyOn(commands, 'cmdPickFolder').mockResolvedValueOnce(null).mockResolvedValueOnce('N:\\Copies');
    fireEvent.click(key('Browse Third Drive Folder'));
    await waitFor(() => expect(commands.cmdPickFolder).toHaveBeenCalledTimes(1));
    expect(order).not.toHaveBeenCalled();
    fireEvent.click(key('Browse Third Drive Folder'));
    await waitFor(() => expect(order).toHaveBeenCalledWith({ do: 'use', dir: 'N:\\Copies' }));
    fireEvent.change(screen.getByLabelText('Third Drive Folder'), { target: { value: ' /mnt/nas ' } });
    fireEvent.click(key('USE THIS FOLDER'));
    await waitFor(() => expect(order).toHaveBeenLastCalledWith({ do: 'use', dir: '/mnt/nas' }));
  });

  it('says what is on it, and warns if it is no other drive', async () => {
    await show({ ...nas, sameDrive: true, waiting: 1 });
    expect(screen.getByTestId('third-pill').textContent).toBe('3RD1 WAIT');
    expect(screen.getByText(/7 takes on it/).textContent).toContain('900 of 4000 GB free');
    expect(screen.getByText(/on the same drive as the recordings/)).toBeTruthy();
    for (const [name, what] of [['CHECK AND COPY NOW', 'again'], ['SAFE EJECT THIRD DRIVE', 'eject'], ['STOP USING IT', 'off']]) {
      fireEvent.click(key(name));
      await waitFor(() => expect(order).toHaveBeenLastCalledWith({ do: what }));
    }
  });

  it.each([
    [{ ...nas }, '3RDOK'],
    [{ ...nas, state: 'AWAY', waiting: 3 }, '3RD3 WAIT'],
    [{ ...nas, state: 'AWAY' }, '3RDAWAY'],
    [{ ...nas, state: 'FULL' }, '3RDFULL'],
    [{ ...nas, state: 'BUSY', now: 'Copying A.WAV' }, '3RDCOPYING'],
    [{ ...nas, problems: ['A.WAV: left alone'] }, '3RDCHECK'],
  ] as [ThirdDrive, string][])('has a pill that tells the state (%#)', async (third, text) => {
    await show(third);
    expect(screen.getByTestId('third-pill').textContent).toBe(text);
  });

  it('shows why a folder was refused, and its warning is one the screen knows', async () => {
    order.mockRejectedValue('choose a folder for the third copy');
    await show(nas);
    fireEvent.click(key('CHECK AND COPY NOW'));
    await waitFor(() => expect(screen.getByRole('alert').textContent).toMatch(/choose a folder/));
    expect(BACKEND_BANNER_CODES).toContain('THIRD_DRIVE');
  });
});
