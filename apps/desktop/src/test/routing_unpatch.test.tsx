import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { CrosspointMatrix } from '../components/patchbay/CrosspointMatrix';
import { OutputMatrixPanel } from '../components/patchbay/OutputMatrixPanel';
import { AudioEngineTab } from '../components/settings/AudioEngineTab';
import { createInitialSnapshot } from '../ipc/seedData';
import { UNPATCHED_INPUT } from '../ipc/types';
import type { AudioDeviceList } from '../ipc/types';
import { useOutputMatrixStore } from '../stores/outputMatrixStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

const DEVICES: AudioDeviceList = {
  inputs: [{ id: 'USB Mic', name: 'USB Mic', channels: 2, sampleRate: 48000, isDefault: true, backend: 'Wasapi' }],
  outputs: [{ id: 'Headphones', name: 'Headphones', channels: 2, sampleRate: 48000, isDefault: true, backend: 'Wasapi' }],
  activeInput: 'none',
  activeOutput: 'none',
  liveActive: false,
  statusMessage: 'Idle',
};

vi.mock('../ipc/commands', async (importOriginal) => {
  const orig = await importOriginal<typeof import('../ipc/commands')>();
  return {
    ...orig,
    cmdListAudioDevices: async () => DEVICES,
    cmdSelectAudioDevice: async () => DEVICES,
  };
});

describe('Routing matrix unpatch + HW OUT auto-enable', () => {
  beforeEach(() => {
    const seed = createInitialSnapshot();
    useTransportStore.setState({ transport: 'idle' });
    useTracksStore.setState({ tracks: seed.tracks });
    useOutputMatrixStore.setState((s) => ({
      matrix: {
        ...s.matrix,
        enabled: false,
        selectedDeviceId: null,
        busRoutes: s.matrix.busRoutes.map((r) => ({ ...r, physicalChannel: r.busIndex + 1 })),
      },
    }));
  });

  it('clicking a patched input crosspoint breaks the link; clicking again re-patches', () => {
    render(<CrosspointMatrix />);
    const cell = screen.getByRole('button', { name: 'Route Input 1 to Track 1' });
    expect(cell).toHaveAttribute('aria-pressed', 'true');

    fireEvent.click(cell);
    expect(useTracksStore.getState().tracks[0].inputSource).toBe(UNPATCHED_INPUT);
    expect(cell).toHaveAttribute('aria-pressed', 'false');

    fireEvent.click(cell);
    expect(useTracksStore.getState().tracks[0].inputSource).toBe(0);
  });

  it('clicking an active output bus crosspoint unpatches the bus', async () => {
    render(<OutputMatrixPanel />);
    const cell = screen.getByRole('button', { name: 'Route HP L (Monitor) to Physical Output 1' });
    expect(cell).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(cell);
    await waitFor(() => expect(useOutputMatrixStore.getState().matrix.busRoutes[0].physicalChannel).toBe(0));

    fireEvent.click(screen.getByRole('button', { name: 'Route HP L (Monitor) to Physical Output 3' }));
    await waitFor(() => expect(useOutputMatrixStore.getState().matrix.busRoutes[0].physicalChannel).toBe(3));
  });

  it('selecting a headphone monitor output arms HW OUT on that device; none disables it', async () => {
    render(<AudioEngineTab />);
    const select = await screen.findByDisplayValue(/None \(HW OUT OFF/);
    await screen.findByRole('option', { name: /Headphones/ });

    fireEvent.change(select, { target: { value: 'Headphones' } });
    await waitFor(() => expect(useOutputMatrixStore.getState().matrix.enabled).toBe(true));
    expect(useOutputMatrixStore.getState().matrix.selectedDeviceId).toBe('out:Headphones');

    fireEvent.change(select, { target: { value: 'none' } });
    await waitFor(() => expect(useOutputMatrixStore.getState().matrix.enabled).toBe(false));
  });

  it('a chosen device that the system does not list while it is open stays visible in the pickers', async () => {
    useOutputMatrixStore.setState((s) => ({
      matrix: { ...s.matrix, enabled: true, selectedDeviceId: 'out:hw:CARD=Dante,DEV=0' },
    }));
    render(<OutputMatrixPanel />);
    const out = await screen.findByRole('combobox', { name: 'Hardware Output Device' });
    expect(out).toHaveDisplayValue('hw:CARD=Dante,DEV=0 [Current]');

    Object.assign(DEVICES, { activeInput: 'hw:CARD=Dante,DEV=0' });
    render(<AudioEngineTab />);
    const input = await screen.findByRole('combobox', { name: /INPUT AUDIO INTERFACE/ });
    await waitFor(() => expect(input).toHaveDisplayValue('hw:CARD=Dante,DEV=0 [Current]'));
    Object.assign(DEVICES, { activeInput: 'none' });
  });
});
