import { fireEvent, render, screen } from '@testing-library/react';
import { act } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { SettingsView } from '../components/settings/SettingsView';
import * as commands from '../ipc/commands';
import { useRuntimeStore } from '../stores/runtimeStore';
import { useTransportStore } from '../stores/transportStore';

describe('Milestone 6 System, Portable Runtime, Updates & Whisper Models UI', () => {
  beforeEach(() => {
    useRuntimeStore.setState({
      strictNdaMode: false,
      updateCheckEnabled: true,
      busyModelId: null,
      statusMessage: null,
      updateStatus: {
        status: 'idle',
        currentVersion: '0.1.0',
        latestVersion: null,
        releaseUrl: null,
        notesSummary: null,
        message: 'Silent check runs only when online.',
      },
    });
  });

  it('toggles Strict NDA mode, runs silent update check, and downloads/removes Whisper base.en', async () => {
    render(<SettingsView />);

    fireEvent.click(screen.getByRole('button', { name: /SYSTEM & MODELS/i }));
    expect(screen.getByText(/PORTABLE USB \(portable\.flag\)/i)).toBeInTheDocument();
    expect(screen.getByText(/ZERO TELEMETRY/i)).toBeInTheDocument();

    // Q54 Strict Studio NDA toggle
    fireEvent.click(screen.getByRole('button', { name: /STRICT NDA MODE: OFF/i }));
    expect(await screen.findByText(/STRICT STUDIO NDA \(PROJECT ONLY\)/i)).toBeInTheDocument();

    // Q27 Silent update check + Air-gapped disable
    fireEvent.click(screen.getByRole('button', { name: 'CHECK FOR UPDATE' }));
    expect(await screen.findByText(/Up to date \(v0\.1\.0\)/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'INTERNET CHECK: ALLOWED' }));
    expect(screen.getByText(/does not ask the release page/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'CHECK FOR UPDATE' })).toBeDisabled();
    // Switched on again: the key works and nothing says that it is off.
    fireEvent.click(screen.getByRole('button', { name: 'INTERNET CHECK: OFF' }));
    expect(screen.queryByText(/does not ask the release page/i)).toBeNull();
    expect(screen.getByRole('button', { name: 'CHECK FOR UPDATE' })).toBeEnabled();

    // Q53 1-click Whisper model download & remove
    fireEvent.click(screen.getByRole('button', { name: 'Download base.en' }));
    expect(await screen.findByText(/Installed base\.en\./i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Remove base.en' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Remove base.en' }));
    expect(await screen.findByText(/Removed local model base\.en/i)).toBeInTheDocument();
  });

  it('shows non-blocking Update Available badge when newer release is reported', () => {
    useRuntimeStore.setState({
      updateStatus: {
        status: 'update_available',
        currentVersion: '0.1.0',
        latestVersion: '0.2.0',
        releaseUrl: 'https://github.com/MalcolmWegg/resonate-recorder/releases/tag/v0.2.0',
        notesSummary: 'Windows MSI & Portable ZIP',
        message: 'Update v0.2.0 available (manual download only).',
      },
    });

    render(<SettingsView />);
    expect(screen.getByLabelText('Update available indicator')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /SYSTEM & MODELS/i }));
    expect(screen.getByText(/UPDATE AVAILABLE: v0\.2\.0/i)).toBeInTheDocument();
  });

  const found = {
    status: 'update_available' as const,
    currentVersion: 'v0.1.5',
    latestVersion: '0.1.6',
    tag: 'v0.1.6',
    installBytes: 6_400_000,
    releaseUrl: 'https://github.com/MalcolmWegg/resonate-recorder/releases/tag/v0.1.6',
    notesSummary: null,
    message: 'Newer build: v0.1.6',
  };

  it('installs a found update only after a second press, and never while recording', async () => {
    const install = vi.spyOn(commands, 'cmdInstallUpdate').mockRejectedValue('the download is damaged');
    useRuntimeStore.setState({ updateStatus: found, installingUpdate: false });
    render(<SettingsView />);
    fireEvent.click(screen.getByRole('button', { name: /SYSTEM & MODELS/i }));
    fireEvent.click(screen.getByRole('button', { name: 'INSTALL UPDATE' }));
    act(() => useTransportStore.setState({ transport: 'recording' }));
    expect(screen.queryByRole('button', { name: 'YES, INSTALL' })).toBeNull();
    expect(screen.getByRole('button', { name: 'NO UPDATE WHILE RECORDING' })).toBeDisabled();
    act(() => useTransportStore.setState({ transport: 'idle' }));
    fireEvent.click(screen.getByRole('button', { name: 'NOT NOW' }));
    expect(install).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'INSTALL UPDATE' }));
    fireEvent.click(screen.getByRole('button', { name: 'YES, INSTALL' }));
    expect(install).toHaveBeenCalledWith('v0.1.6');
    expect(await screen.findByText(/Not installed: the download is damaged/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'INSTALL UPDATE' })).toBeEnabled();
  });

  it('only opens the page when this copy cannot install it', () => {
    useRuntimeStore.setState({ updateStatus: { ...found, installBytes: null }, installingUpdate: false });
    render(<SettingsView />);
    fireEvent.click(screen.getByRole('button', { name: /SYSTEM & MODELS/i }));
    expect(screen.queryByRole('button', { name: 'INSTALL UPDATE' })).toBeNull();
    expect(screen.getByRole('button', { name: 'OPEN DOWNLOAD PAGE' })).toBeInTheDocument();
  });
});
