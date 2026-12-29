import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PlaceByTimecode } from '../components/reports/PlaceByTimecode';
import * as commands from '../ipc/commands';
import * as ipc from '../ipc/place';
import * as delivery from '../ipc/rollDelivery';
import { createInitialSnapshot } from '../ipc/virtualSim';
import { useSlateStore } from '../stores/slateStore';
import { useTakesStore } from '../stores/takesStore';

const [first] = createInitialSnapshot().takes;
const plan: ipc.PlacePlan = {
  takes: [
    { filename: 'A.WAV', tc: '10:00:00:00', packs: [['Anna', 100], ['Ben', 40]], problem: null },
    { filename: 'B.WAV', tc: '11:00:00:00', packs: [], problem: null },
  ],
  files: [
    { name: 'T1.wav', tc: '09:59:00:00', secs: 90, takes: 1, problem: null },
    { name: 'zero.wav', tc: '', secs: 9, takes: 0, problem: 'it has no timecode' },
  ],
};
const w = window as unknown as { __TAURI_INTERNALS__?: object };
const key = (name: RegExp | string) => screen.getByRole('button', { name });

describe('Place by timecode', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    w.__TAURI_INTERNALS__ = {};
    useSlateStore.setState({ roll: 'S002' });
    useTakesStore.setState({ takes: [{ ...first, id: 'b', roll: 'S002' }, { ...first, id: 'a', roll: 'S001' }] });
  });
  afterEach(() => {
    cleanup();
    delete w.__TAURI_INTERNALS__;
  });

  it('shows what belongs where, and what is not used, before anything is written', async () => {
    vi.spyOn(commands, 'cmdPickFolder').mockResolvedValueOnce('/packs').mockResolvedValueOnce('/out');
    const look = vi.spyOn(ipc, 'cmdLookForPacks').mockResolvedValue(plan);
    const place = vi.spyOn(ipc, 'cmdPlacePacks').mockResolvedValue('/out/PLACED_S001: 2 files');
    render(<PlaceByTimecode />);
    fireEvent.change(screen.getByLabelText('ROLL'), { target: { value: 'S001' } });
    fireEvent.click(key('FOLDER WITH PACK FILES…'));
    await waitFor(() => expect(screen.getByText('Anna')).toBeTruthy());
    expect(look).toHaveBeenCalledWith({ roll: 'S001', folder: '/packs', aheadMs: 0 });
    expect(screen.getByText('Ben (40% of the take)')).toBeTruthy();
    expect(screen.getByText('it has no timecode')).toBeTruthy();
    expect(screen.queryByText(/T1\.wav/)).toBeNull();
    expect(place).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('checkbox'));
    fireEvent.click(key('PLACE 1 TAKE…'));
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('PLACED_S001'));
    expect(place).toHaveBeenCalledWith({ roll: 'S001', folder: '/packs', aheadMs: 0 }, false, '/out');
  });

  it('looks again when the clocks are put right, and can be cancelled', async () => {
    vi.spyOn(commands, 'cmdPickFolder').mockResolvedValue('/packs');
    const look = vi.spyOn(ipc, 'cmdLookForPacks').mockResolvedValue(plan);
    render(<PlaceByTimecode />);
    fireEvent.click(key('FOLDER WITH PACK FILES…'));
    await waitFor(() => expect(key('PLACE 1 TAKE…')).toBeTruthy());
    fireEvent.change(screen.getByLabelText('Pack clocks ahead, milliseconds'), { target: { value: '-40' } });
    expect(screen.queryByRole('button', { name: /^PLACE/ })).toBeNull();
    fireEvent.click(key('LOOK AGAIN'));
    await waitFor(() => expect(look).toHaveBeenLastCalledWith({ roll: 'S002', folder: '/packs', aheadMs: -40 }));
    let end = (_: string) => {};
    vi.spyOn(ipc, 'cmdPlacePacks').mockReturnValue(new Promise((r) => (end = r)));
    const cancel = vi.spyOn(delivery, 'cmdCancelWrapPack').mockResolvedValue(null);
    fireEvent.click(await screen.findByRole('button', { name: 'PLACE 1 TAKE…' }));
    fireEvent.click(await screen.findByRole('button', { name: 'CANCEL PLACING' }));
    expect(cancel).toHaveBeenCalled();
    await act(async () => end('done'));
  });

  it('says why a folder cannot be used', async () => {
    vi.spyOn(commands, 'cmdPickFolder').mockResolvedValue('/packs');
    vi.spyOn(ipc, 'cmdLookForPacks').mockRejectedValue('/packs: no such folder');
    render(<PlaceByTimecode />);
    fireEvent.click(key('FOLDER WITH PACK FILES…'));
    await waitFor(() => expect(screen.getByRole('alert').textContent).toMatch(/no such folder/));
  });
});
