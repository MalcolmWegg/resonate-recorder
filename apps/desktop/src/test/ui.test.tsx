import { act, fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import { createInitialSnapshot } from '../ipc/seedData';
import { useLayoutStore } from '../stores/layoutStore';
import { useSlateStore } from '../stores/slateStore';
import { useTakesStore } from '../stores/takesStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

describe('Resonate Recorder Precision Cart UI', () => {
  beforeEach(() => {
    const seed = createInitialSnapshot();
    useTransportStore.setState({ transport: 'idle', toneActive: false, banners: [] });
    useSlateStore.setState({
      project: 'UNTITLED_SHOW',
      roll: 'S001',
      scene: '12A',
      take: 4,
      notes: '',
      wildArmed: false,
      keypadOpen: false,
      keypadTarget: null,
    });
    useTracksStore.setState({ tracks: seed.tracks, armedOnly: false });
    useTakesStore.setState({ takes: seed.takes, allRollsScope: false, playingTakeId: null });
    useLayoutStore.setState({ activeView: 'cart', theme: 'dark', uiScale: 100, rowDensity: 'normal', takeBrowserOpen: false, shortcutsOpen: false, reportModalOpen: false, guestLocked: false });
  });

  it('omits standalone Circle button from Transport Bar and supports Slate Steppers + Touch Keypad', () => {
    render(<App />);

    // Section 5: No standalone Circle button in transport bar
    expect(screen.queryByRole('button', { name: /★ CIRCLE/i })).not.toBeInTheDocument();

    // Tap +A stepper -> 12B and Take resets to T01
    fireEvent.click(screen.getByRole('button', { name: 'Next Scene Letter' }));
    expect(screen.getByRole('button', { name: 'Edit Scene' })).toHaveTextContent('12B');
    expect(screen.getByRole('button', { name: 'Edit Take' })).toHaveTextContent('T01');

    // Open SlateKeypadModal, clear, enter 42C, apply
    fireEvent.click(screen.getByRole('button', { name: 'Edit Scene' }));
    expect(screen.getByRole('dialog', { name: 'Slate Touch Keypad' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'CLR' }));
    fireEvent.click(screen.getByRole('button', { name: '4' }));
    fireEvent.click(screen.getByRole('button', { name: '2' }));
    fireEvent.click(screen.getByRole('button', { name: 'C' }));
    fireEvent.click(screen.getByRole('button', { name: 'APPLY' }));
    expect(screen.getByRole('button', { name: 'Edit Scene' })).toHaveTextContent('42C');
  });

  it('honors Q26 hotkey safety while typing Notes and Section 6 Take Browser ROLL column default', () => {
    render(<App />);

    // Q84: Take Browser drawer hidden by default; open via TAKES toggle
    expect(screen.queryByRole('button', { name: 'ALL ROLLS' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /TAKES/i }));

    // Section 6: ROLL column hidden by default, shown on ALL ROLLS toggle
    expect(screen.queryByRole('columnheader', { name: 'ROLL' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'ALL ROLLS' }));
    expect(screen.getByRole('columnheader', { name: 'ROLL' })).toBeInTheDocument();

    // Q26: Bare Space inside text input does NOT trigger REC
    const notesInput = screen.getByLabelText('Take Notes');
    notesInput.focus();
    fireEvent.keyDown(notesInput, { code: 'Space', key: ' ' });
    expect(useTransportStore.getState().transport).toBe('idle');

    // Ctrl+R DOES start REC even while focused in Notes
    fireEvent.keyDown(notesInput, { key: 'r', ctrlKey: true });
    expect(useTransportStore.getState().transport).toBe('recording');
  });

  it('a take under review plays to its end, at the speed of the clock', async () => {
    vi.useFakeTimers();
    try {
      const take = { ...createInitialSnapshot().takes[0], durationSecs: 4 };
      useTakesStore.setState({ takes: [take], selectedTakeId: take.id });
      useLayoutStore.setState({ takeBrowserOpen: true });
      render(<App />);
      fireEvent.click(screen.getByRole('button', { name: /REVIEW TAKE/ }));
      await act(() => vi.advanceTimersByTimeAsync(3_000));
      expect(useTakesStore.getState().playingTakeId).toBe(take.id);
      expect(Math.abs(useTakesStore.getState().playheadSec - 3)).toBeLessThan(0.25);
      await act(() => vi.advanceTimersByTimeAsync(1_500));
      expect(useTakesStore.getState().playingTakeId).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  }, 30_000);

  it('navigates all 5 cart views and exports Sound Report formats', async () => {
    render(<App />);

    // Screen 2: Crosspoint I/O Matrix
    fireEvent.click(screen.getByRole('button', { name: 'I/O MATRIX' }));
    expect(screen.getByLabelText('Crosspoint I/O Patchbay Matrix')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Route Input 3 to Track 1' }));
    expect(useTracksStore.getState().tracks[0].inputSource).toBe(2);

    // Screen 3: Show Playback + Sample Pads
    fireEvent.click(screen.getByRole('button', { name: 'PLAYBACK' }));
    fireEvent.click(screen.getByRole('tab', { name: 'SHOW CUES' }));
    expect(screen.getByLabelText('Show Playback Engine')).toBeInTheDocument();
    // No demo cue: nothing can play until a real file is loaded.
    expect(screen.getByText(/NO CUES LOADED/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /PLAY CUE/i })).toBeDisabled();

    // Screen 4: Reports & DPC + Sound Report Modal
    fireEvent.click(screen.getByRole('button', { name: 'REPORTS & DPC' }));
    expect(screen.getByLabelText('Reports and DPC Diagnostics')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /OPEN SOUND REPORT GENERATOR/i }));
    expect(screen.getByRole('dialog', { name: 'Sound Report Generator' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'CSV' }));
    fireEvent.click(screen.getByRole('button', { name: /GENERATE & SAVE CSV/i }));
    expect(await screen.findByText(/UNTITLED_SHOW_S001_SoundReport\.csv/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'CLOSE' }));

    // Settings + Q30 Sun Mode toggle
    fireEvent.click(screen.getByRole('button', { name: 'SETTINGS' }));
    expect(screen.getByLabelText('Settings')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'SUN' }));
    expect(useLayoutStore.getState().theme).toBe('sun');
  });
});
