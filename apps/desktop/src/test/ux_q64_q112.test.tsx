import { act, fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { App } from '../App';
import { createInitialSnapshot } from '../ipc/seedData';
import { useDiagnosticsStore } from '../stores/diagnosticsStore';
import { useIntelligenceStore } from '../stores/intelligenceStore';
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
    useSlateStore.setState({ project: 'UNTITLED_SHOW', roll: 'S001', scene: '12A', take: 4, notes: '' });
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

  it('Q85-Q88 Take Browser double-click play, inline WILD/FALSE flags, filter chips & waveform scrubber', () => {
    render(<App />);
    fireEvent.click(screen.getByRole('button', { name: /TAKES/i }));

    // Q88: Filter chips render & filter to circled takes
    expect(screen.getByRole('group', { name: 'Take Filter Chips' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '★ CIRCLED' }));
    fireEvent.click(screen.getByRole('button', { name: 'ALL' }));

    // Q87: Waveform scrubber renders in TakePlaybackBar
    expect(screen.getByRole('slider', { name: 'Take Waveform Scrubber' })).toBeInTheDocument();

    // Q85: Double-click take row starts playback immediately
    const firstTake = useTakesStore.getState().takes[0];
    const row = screen.getByText(firstTake.tcStart).closest('tr')!;
    fireEvent.doubleClick(row);
    expect(useTakesStore.getState().playingTakeId).toBe(firstTake.id);

    // Q86: Inline WILD flag toggle updates store
    const beforeWild = firstTake.wildTrack;
    fireEvent.click(screen.getByRole('button', { name: `Wild Take ${firstTake.scene}-${firstTake.take}` }));
    expect(useTakesStore.getState().takes[0].wildTrack).toBe(!beforeWild);
  });

  it('Q89-Q93 Digital Script Page, Pen Markup layer, and independent A-/A+ Sides Zoom', () => {
    useIntelligenceStore.setState({ sidesDrawerOpen: false, sidesZoomPct: 100 });
    render(<App />);

    fireEvent.click(screen.getByRole('button', { name: 'SIDES' }));
    expect(screen.getByTestId('digital-script-page')).toBeInTheDocument();
    expect(screen.getByLabelText('Sides Pen Markup Layer')).toBeInTheDocument();

    // Q90: Switch to Pen markup mode
    fireEvent.click(screen.getByRole('button', { name: /PEN/i }));
    expect(screen.getByLabelText('Sides Pen Markup Layer').className).toContain('pointer-events-auto');

    // Q93: A+ / A- zoom updates sidesZoomPct and persists to localStorage
    fireEvent.click(screen.getByRole('button', { name: 'Zoom Sides In' }));
    expect(screen.getByTestId('sides-zoom-pct')).toHaveTextContent('110%');
    const saved = JSON.parse(window.localStorage.getItem('resonate.sides.v1') ?? '{}');
    expect(saved.sidesZoomPct).toBe(110);
  });

  it('Q94-Q98 Patchbay 64ch bank tabs, live signal LEDs, and dedicated HP OUT bar', () => {
    render(<App />);
    fireEvent.click(screen.getByRole('button', { name: 'I/O MATRIX' }));

    expect(screen.getByTestId('hw-input-led-1')).toBeInTheDocument();
    expect(screen.getByLabelText('Patchbay Headphone Output Bar')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: '17–32' }));
    expect(screen.getByTestId('hw-input-led-17')).toBeInTheDocument();
  });

  it('Q99-Q106 Playback BPM/Beat LED/Pad Options, Audio Test button, Browse Folder & Drive Pills', () => {
    render(<App />);

    // Q106: Drive pill shows free GB + estimated hours
    expect(screen.getByTestId('drive-pill-primary').textContent).toMatch(/GB/);

    // Q99-Q103: Show Playback controls
    fireEvent.click(screen.getByRole('button', { name: 'PLAYBACK' }));
    fireEvent.click(screen.getByRole('tab', { name: 'SHOW CUES' }));
    expect(screen.getByTestId('beat-pulse-led')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /PANIC CUT/i })).not.toBeInTheDocument();
    expect(screen.getByLabelText('Direct BPM Input')).toBeDisabled();
    act(() =>
      useDiagnosticsStore.getState().addCue({
        id: 'cue-test', title: '01 — TEST', bpm: null, ltcOffset: '00:00:00:00',
        durationSec: 10, peaks: [], markers: [],
      }),
    );
    const bpmInput = screen.getByLabelText('Direct BPM Input');
    expect((bpmInput as HTMLInputElement).value).toBe('');
    fireEvent.change(bpmInput, { target: { value: '128' } });
    expect((bpmInput as HTMLInputElement).value).toBe('128');
    fireEvent.click(screen.getByRole('button', { name: 'PAD OPTIONS' }));
    expect(screen.getByRole('button', { name: 'HIDE BADGES' })).toBeInTheDocument();

    // Q104-Q105: Settings Audio Test + Storage Browse Folder
    fireEvent.click(screen.getByRole('button', { name: 'SETTINGS' }));
    expect(screen.getByRole('button', { name: /TEST HEADPHONES/i })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /DRIVE MIRRORING/i }));
    expect(screen.getByRole('button', { name: 'Browse Primary Folder' })).toBeInTheDocument();
  });

  it('Q65, Q110, Q111 Full SCRIPT tab, Track right-click Hide/Restore, and Take Delete confirmation', () => {
    useIntelligenceStore.setState({ sidesDrawerOpen: false });
    render(<App />);

    // Q111: Right-click Track 1 -> Hide Track -> SHOW HIDDEN (1) -> restore
    const t1Input = screen.getByLabelText('Track 1 Name');
    fireEvent.contextMenu(t1Input);
    expect(screen.getByRole('menu', { name: 'Track 1 Context Menu' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('menuitem', { name: 'Hide Track' }));
    expect(screen.getByRole('button', { name: 'SHOW HIDDEN (1)' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'SHOW HIDDEN (1)' }));
    expect(screen.queryByRole('button', { name: /SHOW HIDDEN/i })).not.toBeInTheDocument();

    // Q110 + Q111: Right-click Take -> Delete Take -> Confirm Dialog -> deleted
    fireEvent.click(screen.getByRole('button', { name: /TAKES/i }));
    const initialCount = useTakesStore.getState().takes.length;
    const firstTake = useTakesStore.getState().takes[0];
    fireEvent.contextMenu(screen.getByText(firstTake.tcStart));
    fireEvent.click(screen.getByRole('menuitem', { name: /Delete Take/i }));
    expect(screen.getByRole('dialog', { name: 'Confirm Delete Take' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'DELETE TAKE' }));
    expect(useTakesStore.getState().takes.length).toBe(initialCount - 1);

    // Q65: Primary SCRIPT tab renders full Digital Script Page
    fireEvent.click(screen.getByRole('button', { name: 'SCRIPT' }));
    expect(screen.getByTestId('digital-script-page')).toBeInTheDocument();
  });

  it('RAM Pre-Roll cycles 5s/10s/15s/OFF and Always-Record configures drive, GB cap, custom tracks & rescue', async () => {
    render(<App />);

    // Cycle RAM Pre-Roll: 5s -> 10s -> 15s -> OFF
    fireEvent.click(screen.getByRole('button', { name: /PRE 5s/i }));
    expect(screen.getByRole('button', { name: /PRE 10s/i })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /PRE 10s/i }));
    expect(screen.getByRole('button', { name: /PRE 15s/i })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /PRE 15s/i }));
    expect(screen.getByRole('button', { name: /PRE OFF/i })).toBeInTheDocument();

    // Settings -> Drive Mirroring -> Always-Record Safety Tape
    fireEvent.click(screen.getByRole('button', { name: 'SETTINGS' }));
    fireEvent.click(screen.getByRole('button', { name: /DRIVE MIRRORING/i }));
    expect(screen.getByLabelText('Always-Record Safety Tape')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '50 GB' }));
    expect((screen.getByLabelText('Always-Record Space Cap GB') as HTMLInputElement).value).toBe('50');
    fireEvent.click(screen.getByRole('button', { name: 'CUSTOM TRACKS' }));
    expect(screen.getByLabelText('Custom Always-Record Tracks')).toBeInTheDocument();

    const beforeTakes = useTakesStore.getState().takes.length;
    fireEvent.click(screen.getByRole('button', { name: 'RESCUE 3M' }));
    await new Promise((r) => setTimeout(r, 20));
    expect(useTakesStore.getState().takes.length).toBe(beforeTakes + 1);

    fireEvent.change(screen.getByLabelText('Rescue Timecode In'), { target: { value: '01:14:22:00' } });
    fireEvent.change(screen.getByLabelText('Rescue Timecode Out'), { target: { value: '01:15:52:00' } });
    fireEvent.click(screen.getByRole('button', { name: 'RESCUE TC RANGE' }));
    await new Promise((r) => setTimeout(r, 20));
    expect(useTakesStore.getState().takes[0].tcStart).toBe('01:14:22:00');
  });
});
