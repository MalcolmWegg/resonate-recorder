import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { App } from '../App';
import {
  SEED_PINNED_CUES,
  SEED_QC_MARKERS,
  SEED_RF_OVERLAY,
  SEED_SIDES_DOC,
  SEED_TRANSCRIPTS,
} from '../ipc/intelligenceSeed';
import { createInitialSnapshot } from '../ipc/virtualSim';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useLayoutStore } from '../stores/layoutStore';
import { useSlateStore } from '../stores/slateStore';
import { useTakesStore } from '../stores/takesStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

describe('Milestone 7 Signature Differentiators UI', () => {
  beforeEach(() => {
    const snap = createInitialSnapshot();
    useLayoutStore.setState({ activeView: 'cart', guestLocked: false });
    useTransportStore.setState({ transport: 'idle' });
    useSlateStore.setState({ scene: '12A', take: 4, roll: 'S001' });
    useTracksStore.setState({ tracks: snap.tracks, armedOnly: false });
    useTakesStore.setState({
      takes: snap.takes,
      searchQuery: '',
      allRollsScope: false,
      selectedTakeId: snap.takes[0]?.id ?? null,
      playingTakeId: null,
      playheadSec: 0,
    });
    useIntelligenceStore.setState({
      sidesDrawerOpen: false,
      sidesPopOut: false,
      rawPdfFallback: false,
      sidesImportOpen: false,
      sidesDoc: SEED_SIDES_DOC,
      callSheet: null,
      pinnedCues: SEED_PINNED_CUES,
      autoFollowEnabled: false,
      autoFollowManualPaused: false,
      autoFollowDpcPaused: false,
      activeElementId: 'el-0002',
      activeSpeakerTracks: [4],
      nextSpeakerTracks: [5],
      nextSpeakerLabel: 'NEXT: CH 06 SARAH',
      rfByTrack: SEED_RF_OVERLAY,
      qcMarkers: SEED_QC_MARKERS,
      transcripts: [
        ...SEED_TRANSCRIPTS,
        {
          takeId: 'take-roll2',
          roll: 'S002',
          scene: '14C',
          take: 1,
          modelId: 'base.en',
          language: 'en',
          segments: [
            {
              startSec: 4.0,
              endSec: 7.0,
              timecode: '02:15:10:00',
              text: 'Helicopter landing on the rooftop helipad.',
              confidence: 0.94,
            },
          ],
        },
      ],
      timeMachine: {
        armed: true,
        capacityMins: 10,
        bufferedSecs: 412,
        captureWindowSecs: 120,
        lastSavedMessage: null,
      },
      lastSrtExportMessage: null,
    });
  });

  it('renders Sides drawer with Q51 Dual Dialogue, Q52 pinned cues, Raw PDF toggle, safety rule, and line-to-take jump', () => {
    render(<App />);

    fireEvent.click(screen.getByRole('button', { name: 'SIDES' }));
    expect(screen.getByLabelText('Production Sides Panel')).toBeInTheDocument();
    expect(screen.getByText(/SCENE 12A — INT\. WAREHOUSE - NIGHT/i)).toBeInTheDocument();
    expect(screen.getByLabelText('Dual Dialogue')).toBeInTheDocument();
    expect(screen.getByText('NEXT: CH 06 SARAH')).toBeInTheDocument();

    // Safety Rule (SIDES_INTEGRATION §3): clicking character name never arms/disarms/mutes track
    const beforeArmed = useTracksStore.getState().tracks[4].armed;
    const beforeMute = useTracksStore.getState().tracks[4].mute;
    fireEvent.click(screen.getAllByText('ALEX')[0]);
    expect(useTracksStore.getState().tracks[4].armed).toBe(beforeArmed);
    expect(useTracksStore.getState().tracks[4].mute).toBe(beforeMute);

    // Line-to-take playback jump
    fireEvent.click(screen.getByRole('button', { name: /▶ T01 01:02:11:04/i }));
    expect(useTakesStore.getState().playingTakeId).toBe('tk-0001');
    expect(useTakesStore.getState().playheadSec).toBeCloseTo(3.5, 1);

    // Q52 Pin and remove Sound Cue
    fireEvent.click(screen.getAllByRole('button', { name: '+ CUE' })[0]);
    fireEvent.change(screen.getByLabelText('New Script Cue'), {
      target: { value: 'Boom 2 watch ceiling fan' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Pin Script Cue' }));
    expect(screen.getByText(/CUE: Boom 2 watch ceiling fan/i)).toBeInTheDocument();
    fireEvent.click(screen.getByLabelText('Remove cue Boom 2 watch ceiling fan'));
    expect(screen.queryByText(/CUE: Boom 2 watch ceiling fan/i)).not.toBeInTheDocument();

    // Raw PDF Fallback toggle + Pop-Out toggle
    fireEvent.click(screen.getByRole('button', { name: 'RAW PDF' }));
    expect(screen.getByText(/RAW PDF FALLBACK VIEW/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'SCRIPT PAGE' }));
    expect(screen.getByLabelText('Dual Dialogue')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'POP-OUT' }));
    expect(screen.getByRole('button', { name: 'DOCK' })).toBeInTheDocument();
  });

  it('supports Q55 roll-scoped Whisper transcript search, jump playback, and .SRT export', async () => {
    render(<App />);

    fireEvent.click(screen.getByRole('button', { name: /TAKES/i }));
    const searchInput = screen.getByLabelText('Search Takes');
    fireEvent.change(searchInput, { target: { value: 'generator' } });
    expect(screen.getByLabelText('Transcript Search Hits')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /12A_T01 01:02:11:04/i }));
    expect(useTakesStore.getState().playingTakeId).toBe('tk-0001');
    expect(useTakesStore.getState().playheadSec).toBeCloseTo(3.5, 1);

    // Q55 scope: S002 transcript hidden on active roll S001 until ALL ROLLS toggled ON
    fireEvent.change(searchInput, { target: { value: 'helipad' } });
    expect(screen.queryByLabelText('Transcript Search Hits')).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'ALL ROLLS' }));
    expect(screen.getByLabelText('Transcript Search Hits')).toBeInTheDocument();

    // Export .SRT for selected take
    fireEvent.click(screen.getByRole('button', { name: 'EXPORT .SRT' }));
    expect(await screen.findByText(/EXPORTED 12A_T01\.srt/i)).toBeInTheDocument();
  });

  it('renders Mix Guardian QC Radar, RF/TX battery overlays, Time-Machine rehearsal save, and Call Sheet import', async () => {
    render(<App />);

    // Mix Guardian QC Radar markers + dismiss
    expect(screen.getByLabelText('Mix Guardian QC Radar')).toBeInTheDocument();
    expect(screen.getByText('Ø PHASE')).toBeInTheDocument();
    expect(screen.getByText('60Hz HUM')).toBeInTheDocument();
    fireEvent.click(screen.getByLabelText('Dismiss QC marker 60Hz HUM on Boom 1'));
    expect(screen.queryByText('60Hz HUM')).not.toBeInTheDocument();

    // RF / TX Battery overlay badges on Lav track strips
    expect(screen.getByTitle(/TX Batt 78%/i)).toBeInTheDocument();
    expect(screen.getByTitle(/TX Batt 12%/i)).toBeInTheDocument();
    expect(screen.getByTitle(/currently speaking/i)).toBeInTheDocument();
    expect(screen.getByTitle(/next speaker cue/i)).toBeInTheDocument();

    // Time-Machine hard-yields while recording (Capture Always Wins)
    expect(useIntelligenceStore.getState().saveTimeMachineRehearsal(true)).toBe(false);
    expect(useTakesStore.getState().jumpToTakeAtOffset('tk-0001', 3.5, true)).toBe(false);

    // Time-Machine Rehearsal Save when idle
    const initialTakeCount = useTakesStore.getState().takes.length;
    fireEvent.click(screen.getByRole('button', { name: 'SAVE LAST 2M' }));
    expect(useTakesStore.getState().takes.length).toBe(initialTakeCount + 1);
    expect(useTakesStore.getState().takes[0].wildTrack).toBe(true);
    expect(screen.getByText(/SAVED 12A_T04_REHEARSAL\.WAV/i)).toBeInTheDocument();

    // Call Sheet CSV Import via Sides modal
    fireEvent.click(screen.getByRole('button', { name: 'SIDES' }));
    fireEvent.click(screen.getByRole('button', { name: 'IMPORT' }));
    fireEvent.click(screen.getByRole('button', { name: 'CALL SHEET CSV' }));
    const importBtn = screen.getByRole('button', { name: /IMPORT CALL SHEET/i });
    expect(importBtn).toBeDisabled(); // nothing is pre-filled
    fireEvent.change(screen.getByPlaceholderText(/LOADING DOCK/), {
      target: { value: 'Scene,Set,D/N,Pages\n12A,EXT. DOCK,N,1 2/8\n12B,INT. CATWALK,N,6/8' },
    });
    fireEvent.click(importBtn);
    expect(await screen.findByText(/SHOOT ORDER: 12A → 12B/i)).toBeInTheDocument();
  });
});
