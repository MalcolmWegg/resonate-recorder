import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { App } from '../App';
import { createInitialSnapshot } from '../ipc/seedData';
import { useLayoutStore } from '../stores/layoutStore';
import { useSlateStore } from '../stores/slateStore';
import { useTakesStore } from '../stores/takesStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

describe('Locked UI/UX Decisions (Q64-Q112 Phase 1)', () => {
  beforeEach(() => {
    window.localStorage.clear();
    const seed = createInitialSnapshot();
    useTransportStore.setState({ transport: 'idle', tcLocked: true, toneActive: false, banners: [] });
    useSlateStore.setState({ project: 'NORTH_STAR', roll: 'S001', scene: '12A', take: 4, notes: '' });
    useTracksStore.setState({ tracks: seed.tracks, armedOnly: false, lastArmedIndex: null });
    useTakesStore.setState({ takes: seed.takes, allRollsScope: false, playingTakeId: null });
    useLayoutStore.setState({
      activeView: 'cart',
      theme: 'dark',
      uiScale: 100,
      rowDensity: 'normal',
      takeBrowserOpen: false,
      shortcutsOpen: false,
      reportModalOpen: false,
      guestLocked: false,
    });
  });

  it('Q64 overflow menu, Q73 quick note chips, Q75 row density, and Q112 shortcuts overlay', () => {
    render(<App />);

    // Q64: Overflow menu holds secondary controls
    fireEvent.click(screen.getByRole('button', { name: 'More Controls' }));
    expect(screen.getByRole('menu', { name: 'Secondary Top Bar Controls' })).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: /UI SCALE/i })).toBeInTheDocument();

    // Q70: Elapsed take timer present under hero timecode
    expect(screen.getByTestId('take-elapsed-timer')).toHaveTextContent('00:00');

    // Q73: 1-tap preset note chips append immediately
    fireEvent.click(screen.getByRole('button', { name: '+Plane' }));
    expect(useSlateStore.getState().notes).toContain('Plane');

    // Q75: Row density cycles NORMAL -> LARGE -> COMPACT
    fireEvent.click(screen.getByRole('button', { name: 'NORMAL' }));
    expect(useLayoutStore.getState().rowDensity).toBe('large');

    // Q108: Persisted to localStorage
    const persisted = JSON.parse(window.localStorage.getItem('resonate.layout.v1') ?? '{}');
    expect(persisted.rowDensity).toBe('large');

    // Q112: ? opens shortcuts overlay, Esc dismisses it
    fireEvent.keyDown(window, { key: '?' });
    expect(screen.getByRole('dialog', { name: 'Keyboard Shortcuts' })).toBeInTheDocument();
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByRole('dialog', { name: 'Keyboard Shortcuts' })).not.toBeInTheDocument();
  });

  it('Q79 Enter jumps to next track name and Q80 ARM ALL / DISARM ALL toggles armable tracks', () => {
    render(<App />);

    // Q79: Enter on Track 1 name focuses Track 2 name
    const t1 = screen.getByLabelText('Track 1 Name');
    const t2 = screen.getByLabelText('Track 2 Name');
    t1.focus();
    fireEvent.keyDown(t1, { key: 'Enter' });
    expect(document.activeElement).toBe(t2);

    // Q80: ARM ALL / DISARM ALL
    const armBtn = screen.getByRole('button', { name: /ARM ALL|DISARM ALL/i });
    fireEvent.click(armBtn);
    const nonLtc = useTracksStore.getState().tracks.filter((t) => !t.ltcChannel);
    const armedCount = nonLtc.filter((t) => t.armed).length;
    expect(armedCount === 0 || armedCount === nonLtc.length).toBe(true);

    // Q109: Static status footer present
    expect(screen.getByTestId('status-footer-text')).toBeInTheDocument();
  });
});
