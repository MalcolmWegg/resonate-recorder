import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { SettingsView } from '../components/settings/SettingsView';
import { useRuntimeStore } from '../stores/runtimeStore';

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
});
