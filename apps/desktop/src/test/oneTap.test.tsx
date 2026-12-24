/** One tap that did more, or something else, than the screen said. */
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

import { CrosspointMatrix } from '../components/patchbay/CrosspointMatrix';
import { RecStatusBanner } from '../components/hero/RecStatusBanner';
import { PreflightPanel } from '../components/reports/PreflightPanel';
import { StorageTab } from '../components/settings/StorageTab';
import { SlateKeypadModal } from '../components/slate/SlateKeypadModal';
import { useDiagnosticsStore } from '../stores/diagnosticsStore';
import { useSlateStore } from '../stores/slateStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

let answers: Record<string, (args: Record<string, unknown>) => unknown> = {};

beforeEach(() => {
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
  answers = {};
  invokeMock.mockReset();
  invokeMock.mockImplementation(async (cmd: string, args: Record<string, unknown>) => {
    if (!answers[cmd]) throw new Error(`not asked: ${cmd}`);
    return answers[cmd](args);
  });
  useTransportStore.setState({ transport: 'idle', banners: [], hidden: {}, preRollEnabled: true, preRollSecs: 5 });
});

describe('one tap', () => {
  it('a folder that was picked is in use at once', async () => {
    const now = { primaryDir: '/old', backupDir: '/mirror' as string | null };
    answers = {
      get_storage_paths: () => ({ ...now }),
      set_storage_paths: (a) => Object.assign(now, { primaryDir: a.primaryDir, backupDir: a.backupDir }),
      pick_folder: () => '/new',
    };
    render(<StorageTab />);
    await waitFor(() => expect(screen.getByLabelText('Primary Recording Directory')).toHaveValue('/old'));
    fireEvent.click(screen.getByLabelText('Browse Primary Folder'));
    await waitFor(() => expect(now).toEqual({ primaryDir: '/new', backupDir: '/mirror' }));
  });

  it('the first key replaces the old take number', () => {
    useSlateStore.setState({ keypadOpen: true, keypadTarget: { kind: 'slate_take' }, keypadInitial: '3' });
    render(<SlateKeypadModal />);
    expect(screen.getByTestId('keypad-readout')).toHaveTextContent('3');
    fireEvent.click(screen.getByRole('button', { name: '5' }));
    expect(screen.getByTestId('keypad-readout')).toHaveTextContent(/^5$/);
    fireEvent.click(screen.getByRole('button', { name: '1' }));
    expect(screen.getByTestId('keypad-readout')).toHaveTextContent(/^51$/);
    act(() => useSlateStore.getState().closeKeypad());
  });

  it('a letter still goes behind the scene number', () => {
    useSlateStore.setState({ keypadOpen: true, keypadTarget: { kind: 'slate_scene' }, keypadInitial: '12' });
    render(<SlateKeypadModal />);
    fireEvent.click(screen.getByRole('button', { name: 'A' }));
    expect(screen.getByTestId('keypad-readout')).toHaveTextContent(/^12A$/);
    act(() => useSlateStore.getState().closeKeypad());
  });

  it('BKSP still corrects the old value', () => {
    useSlateStore.setState({ keypadOpen: true, keypadTarget: { kind: 'slate_scene' }, keypadInitial: '12A' });
    render(<SlateKeypadModal />);
    fireEvent.click(screen.getByRole('button', { name: 'BKSP' }));
    fireEvent.click(screen.getByRole('button', { name: 'B' }));
    expect(screen.getByTestId('keypad-readout')).toHaveTextContent(/^12B$/);
    act(() => useSlateStore.getState().closeKeypad());
  });

  it('the straight patch asks first, and is not on the outputs', () => {
    const before = useTracksStore.getState().tracks.map((t) => (t.index === 1 ? { ...t, inputSource: 7 } : t));
    useTracksStore.setState({ tracks: before });
    render(<CrosspointMatrix />);
    fireEvent.click(screen.getByRole('button', { name: '1:1 STRAIGHT PATCH' }));
    fireEvent.click(screen.getByRole('button', { name: 'CANCEL' }));
    expect(useTracksStore.getState().tracks).toEqual(before);
    fireEvent.click(screen.getByRole('tab', { name: /OUTPUTS/ }));
    expect(screen.queryByRole('button', { name: '1:1 STRAIGHT PATCH' })).toBeNull();
  });

  it('a pre-roll the recorder refuses is not shown', async () => {
    useTransportStore.getState().cyclePreRollSecs();
    useTransportStore.getState().cyclePreRollSecs();
    expect(useTransportStore.getState().preRollSecs).toBe(15);
    await waitFor(() => expect(useTransportStore.getState().preRollSecs).toBe(5));
    expect(useTransportStore.getState().banners.some((b) => b.code === 'PRE_ROLL')).toBe(true);
  });

  it('a failed start does not look like a rolling take', () => {
    useTransportStore.getState().pushBanner({ id: 'x', severity: 'CRITICAL', code: 'REC_FAIL', message: 'NOT RECORDING' });
    render(<RecStatusBanner />);
    expect(screen.getByRole('alert').className).not.toContain('bg-status-rec');
  });

  it('the pre-flight says what to do', () => {
    useDiagnosticsStore.setState({
      preflight: {
        ...useDiagnosticsStore.getState().preflight,
        items: [{ id: 'p', label: 'Power plan', status: 'Warn', detail: 'Balanced', remediation: 'Choose High performance' }],
      },
    });
    render(<PreflightPanel />);
    fireEvent.click(screen.getByRole('button', { name: 'SHOW RESULTS' }));
    expect(screen.getByText(/Choose High performance/)).toBeInTheDocument();
  });
});
