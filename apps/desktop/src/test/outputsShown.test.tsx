/**
 * HW OUT, LTC OUT and the output picker must never claim more than the interface does.
 */
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

import { HwOutKeys } from '../components/common/HwOutKeys';
import { MixerFaderStrip } from '../components/mixer/MixerFaderStrip';
import { OutputMatrixPanel } from '../components/patchbay/OutputMatrixPanel';
import { createInitialSnapshot } from '../ipc/virtualSim';
import { useOutputMatrixStore, type OutputMatrixStateDto } from '../stores/outputMatrixStore';

const clean = useOutputMatrixStore.getState().matrix;
const device = (name: string, isDefault: boolean) => ({
  id: `out:${name}`, name, channels: 8, sampleRate: 48000, isDefault, backend: 'WASAPI',
});
const show = (m: Partial<OutputMatrixStateDto>) =>
  act(() => useOutputMatrixStore.setState({ matrix: { ...clean, ...m } }));

beforeEach(() => {
  invokeMock.mockReset();
  useOutputMatrixStore.setState({ matrix: clean });
});
afterEach(() => {
  delete (window as unknown as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__;
});

describe('outputs as they really are', () => {
  it('says so when the interface stopped, and when timecode has no output to go to', () => {
    render(<HwOutKeys />);
    const names = () => screen.getAllByRole('button').map((b) => b.textContent);
    const on = { enabled: true, liveStreamActive: true, ltcOutEnabled: true, outputChannels: 8 };
    show({ ...on, liveStreamActive: false });
    expect(names()).toEqual(['HW OUT: STOPPED', 'LTC OUT: STOPPED']);
    show({ ...on, outputChannels: 2 });
    expect(names()).toEqual(['HW OUT: LIVE', 'LTC OUT: NO OUT 8 HERE']);
    show({ ...on, busRoutes: clean.busRoutes.map((r) => ({ ...r, physicalChannel: 0 })) });
    expect(names()).toEqual(['HW OUT: LIVE', 'LTC OUT: NOT PATCHED']);
    show(on);
    expect(names()).toEqual(['HW OUT: LIVE', 'LTC OUT: ON']);
  });

  it('HW OUT opens the device the picker shows', async () => {
    (window as unknown as { __TAURI_INTERNALS__: object }).__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation(async (cmd: string) =>
      cmd === 'list_output_devices' ? [device('Dante', false), device('Speakers', true)] : { ...clean },
    );
    render(<OutputMatrixPanel />);
    const picker = await screen.findByRole('combobox', { name: 'Hardware Output Device' });
    // Nothing chosen yet: the system default is what would open, wherever it is in the list.
    await waitFor(() => expect(picker).toHaveValue('out:Speakers'));

    fireEvent.change(picker, { target: { value: 'out:Dante' } });
    fireEvent.click(screen.getByRole('button', { name: /^LTC OUT/ }));
    await waitFor(() => expect(invokeMock.mock.calls.map((c) => c[0])).toContain('set_output_bus_options'));
    await act(async () => undefined);
    expect(picker).toHaveValue('out:Dante');
    fireEvent.click(screen.getByRole('button', { name: 'Toggle Hardware Audio Outputs' }));
    await waitFor(() =>
      expect(invokeMock.mock.calls).toContainEqual([
        'set_hardware_output_enabled',
        { enabled: true, deviceId: 'out:Dante' },
      ]),
    );
  });

  it('a small pan is not shown as centre', () => {
    show({ trackSends: clean.trackSends.map((s) => (s.index === 4 ? { ...s, pan: 0.1 } : s)) });
    render(<MixerFaderStrip track={createInitialSnapshot().tracks[4]} />);
    expect(screen.getByText('R10')).toBeInTheDocument();
  });
});
