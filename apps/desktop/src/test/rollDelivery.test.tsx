import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { act } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { RollDeliveryPanel } from '../components/reports/RollDeliveryPanel';
import * as ipc from '../ipc/rollDelivery';
import type { RollDelivery } from '../ipc/rollDelivery';
import { useDiagnosticsStore } from '../stores/diagnosticsStore';
import { useSlateStore } from '../stores/slateStore';
import { useTransportStore } from '../stores/transportStore';

const TWO: RollDelivery = {
  now: null,
  rolls: [
    {
      roll: 'S002',
      takes: 1,
      withoutBackup: 0,
      waiting: false,
      drives: [
        { label: 'MAIN', listedAtMs: null },
        { label: 'BACKUP', listedAtMs: null },
      ],
    },
    {
      roll: 'S001',
      takes: 12,
      withoutBackup: 2,
      waiting: false,
      drives: [
        { label: 'MAIN', listedAtMs: Date.UTC(2026, 11, 24, 12) },
        { label: 'BACKUP', listedAtMs: null },
      ],
    },
  ],
};

const show = async (seen: RollDelivery | null) => {
  vi.spyOn(ipc, 'cmdGetRollDelivery').mockResolvedValue(seen);
  await act(async () => void render(<RollDeliveryPanel />));
};
const key = (roll: string) =>
  screen.getByRole('button', { name: `Write reports and checksums of roll ${roll}` });

describe('ROLL DELIVERY', () => {
  beforeEach(() => {
    useSlateStore.setState({ roll: 'S002' });
    useTransportStore.setState({ transport: 'idle' });
  });
  afterEach(() => {
    vi.restoreAllMocks();
    useTransportStore.setState({ transport: 'idle' });
  });

  it('shows per roll and drive what is there and what is missing', async () => {
    await show(TWO);
    expect(screen.getByText('S002 (ACTIVE)')).toBeTruthy();
    expect(screen.getByText('12 takes')).toBeTruthy();
    expect(screen.getByText(/MAIN: CHECKSUMS .*26/)).toBeTruthy();
    expect(screen.getAllByText('BACKUP: NO CHECKSUMS')).toHaveLength(2);
    expect(screen.getByText('2 WITHOUT BACKUP')).toBeTruthy();
    expect(key('S001').textContent).toBe('WRITE AGAIN');
  });

  it('asks the recorder for one roll and says why it cannot', async () => {
    const write = vi.spyOn(ipc, 'cmdWriteRollLists').mockResolvedValue(null);
    await show(TWO);
    fireEvent.click(key('S002'));
    await waitFor(() => expect(write).toHaveBeenCalledWith('S002'));
    write.mockRejectedValue('roll S002 has no takes');
    fireEvent.click(key('S002'));
    expect((await screen.findByRole('alert')).textContent).toBe('roll S002 has no takes');
  });

  it('is locked while recording and says that the rest comes after the take', async () => {
    useTransportStore.setState({ transport: 'recording' });
    const rolls = TWO.rolls.map((r) => ({ ...r, waiting: true }));
    await show({ now: null, rolls });
    expect(key('S001')).toHaveProperty('disabled', true);
    expect(screen.getByRole('status').textContent).toBe('GOES ON AFTER THE TAKE');
  });

  it('ejects a drive, and in spite of a problem only when asked again', async () => {
    const drive = (role: 'PRIMARY' | 'BACKUP', status: 'OK' | 'EJECTED') => ({
      id: role,
      role,
      label: role,
      path: role,
      volumeGuid: '',
      freeGb: 100,
      remainingHhmm: '9h 00m',
      status,
      queuePct: 0,
      verifiedCount: 0,
    });
    useDiagnosticsStore.setState({ drives: [drive('PRIMARY', 'EJECTED'), drive('BACKUP', 'OK')] });
    const eject = vi.spyOn(ipc, 'cmdEjectDrive').mockRejectedValue('a program still has a file open');
    await show(TWO);
    expect(screen.getByRole('button', { name: 'MAIN EJECTED' })).toHaveProperty('disabled', true);
    expect(screen.queryByText(/ANYWAY/)).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'SAFE EJECT BACKUP' }));
    expect((await screen.findByRole('alert')).textContent).toMatch(/still has a file open/);
    expect(screen.queryByText(/ANYWAY/)).toBeNull();
    eject.mockResolvedValue({ ejected: false, text: 'S001_T01.WAV is not what was recorded' });
    fireEvent.click(screen.getByRole('button', { name: 'SAFE EJECT BACKUP' }));
    await waitFor(() => expect(screen.getByRole('alert').textContent).toMatch(/not what was recorded/));
    expect(eject).toHaveBeenLastCalledWith('BACKUP', false);
    eject.mockResolvedValue({ ejected: true, text: 'E:\\ can be taken out' });
    fireEvent.click(screen.getByRole('button', { name: 'EJECT BACKUP ANYWAY' }));
    await waitFor(() => expect(screen.getByRole('alert').textContent).toMatch(/can be taken out/));
    expect(eject).toHaveBeenLastCalledWith('BACKUP', true);
  });

  it('makes a wrap pack where the operator says, and can be told to stop', async () => {
    const pick = vi.spyOn(ipc, 'cmdPickPackFolder').mockResolvedValue(null);
    let end = (_text: string) => {};
    const make = vi
      .spyOn(ipc, 'cmdMakeWrapPack')
      .mockImplementation(() => new Promise((resolve) => (end = resolve)));
    const cancel = vi.spyOn(ipc, 'cmdCancelWrapPack').mockResolvedValue(null);
    await show(TWO);
    const packKey = screen.getByRole('button', { name: 'Wrap pack of roll S001' });
    await act(async () => void fireEvent.click(packKey));
    expect(make).not.toHaveBeenCalled();

    pick.mockResolvedValue('F:/');
    fireEvent.click(screen.getByLabelText('Separate mono files too'));
    await act(async () => void fireEvent.click(packKey));
    expect(make).toHaveBeenCalledWith('S001', 'F:/', true);
    expect(packKey).toHaveProperty('disabled', true);
    fireEvent.click(screen.getByRole('button', { name: 'CANCEL WRAP PACK' }));
    expect(cancel).toHaveBeenCalled();
    await act(async () => end('F:/DELIVERY_S001: 23 files'));
    expect(screen.getByText('F:/DELIVERY_S001: 23 files')).toBeTruthy();
    expect(packKey).toHaveProperty('disabled', false);
  });

  it('is not there in the browser preview', async () => {
    await show(null);
    expect(screen.queryByLabelText('Roll delivery')).toBeNull();
  });
});
