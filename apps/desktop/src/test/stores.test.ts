import { beforeEach, describe, expect, it, vi } from 'vitest';
import { broadcastScaleNorm } from '../ipc/meterBus';
import { createInitialSnapshot } from '../ipc/seedData';
import {
  exportResonateProfileJson,
  importResonateProfileJson,
  markFalseTakeAction,
  requestSafeCloseAction,
  startRecordingAction,
  stopRecordingAction,
  toggleToneAction,
  triggerNewRollAction,
} from '../stores/actions';
import { useLayoutStore } from '../stores/layoutStore';
import { useMonitorStore } from '../stores/monitorStore';
import { useOutputMatrixStore } from '../stores/outputMatrixStore';
import { stepSceneLetter, stepSceneNumber, useSlateStore } from '../stores/slateStore';
import { useTakesStore } from '../stores/takesStore';
import { useTracksStore } from '../stores/tracksStore';
import { useTransportStore } from '../stores/transportStore';

function resetStores() {
  const seed = createInitialSnapshot();
  useTransportStore.setState({
    transport: 'idle',
    timecode: seed.timecode,
    sampleRate: 48000,
    bitDepth: 24,
    fps: '23.976',
    toneActive: false,
    holdToneOnRec: false,
    banners: [],
  });
  useSlateStore.setState({
    project: seed.project,
    roll: 'S001',
    scene: '12A',
    take: 4,
    wildArmed: false,
    notes: '',
    keypadOpen: false,
    keypadTarget: null,
  });
  useTracksStore.setState({ tracks: seed.tracks, armedOnly: false });
  useTakesStore.setState({ takes: seed.takes, playingTakeId: null, allRollsScope: false });
  useMonitorStore.setState({ ...seed.monitor });
  useLayoutStore.setState({ activeView: 'cart', theme: 'dark', uiScale: 100 });
}

describe('Resonate Recorder Core Cart Contracts', () => {
  beforeEach(resetStores);

  it('enforces Q3 auto-increment, Live-Roll locks, Q49 tone auto-off, Q56 close guard, and False Take decrement', () => {
    toggleToneAction();
    expect(useTransportStore.getState().toneActive).toBe(true);

    // Start take playback first, then confirm REC hard-yields it
    expect(useTakesStore.getState().startTakePlayback('tk-0003', false)).toBe(true);
    startRecordingAction();

    expect(useTransportStore.getState().transport).toBe('recording');
    expect(useTakesStore.getState().playingTakeId).toBeNull();
    expect(useTransportStore.getState().toneActive).toBe(false);

    // Live-Roll Locks: Arm, SampleRate, BitDepth blocked while rolling
    expect(useTracksStore.getState().toggleArm(0, true)).toBe(false);
    expect(useTransportStore.getState().setSampleRate(96000)).toBe(false);
    expect(useTransportStore.getState().setBitDepth(32)).toBe(false);

    // Q56 Accidental Close Guard blocks close with non-blocking banner
    expect(requestSafeCloseAction()).toBe(false);
    expect(useTransportStore.getState().banners.some((b) => b.code === 'CLOSE_GUARD')).toBe(true);

    stopRecordingAction();
    expect(useTransportStore.getState().transport).toBe('idle');
    expect(useSlateStore.getState().take).toBe(5);
    expect(requestSafeCloseAction()).toBe(true);

    markFalseTakeAction();
    expect(useSlateStore.getState().take).toBe(4);
    expect(useTakesStore.getState().takes[0].falseTake).toBe(true);
  });

  it('keeps Wild Track from advancing main Scene Take counter and excludes LTC channel', () => {
    useSlateStore.getState().setWildArmed(true);
    startRecordingAction();
    stopRecordingAction();
    expect(useSlateStore.getState().take).toBe(4);
    expect(useTakesStore.getState().takes[0].wildTrack).toBe(true);

    // LTC channel (index 15) cannot be armed
    expect(useTracksStore.getState().toggleArm(15, false)).toBe(false);
    expect(useTracksStore.getState().tracks[15].armed).toBe(false);
  });

  it('enforces Q11 Exclusive vs Additive Solo, Q12 Stereo Link, and Q62 Slate vs PL exclusivity', () => {
    useTracksStore.getState().toggleSolo(2, 'EXCLUSIVE', false);
    expect(useTracksStore.getState().tracks[2].solo).toBe(true);
    useTracksStore.getState().toggleSolo(4, 'EXCLUSIVE', false);
    expect(useTracksStore.getState().tracks[2].solo).toBe(false);
    expect(useTracksStore.getState().tracks[4].solo).toBe(true);

    // Additive Solo via Shift
    useTracksStore.getState().toggleSolo(2, 'EXCLUSIVE', true);
    expect(useTracksStore.getState().tracks[2].solo).toBe(true);
    expect(useTracksStore.getState().tracks[4].solo).toBe(true);

    // Q12 Stereo linked pair (Ch 0 + Ch 1) arm together
    useTracksStore.getState().toggleArm(0, false);
    expect(useTracksStore.getState().tracks[0].armed).toBe(false);
    expect(useTracksStore.getState().tracks[1].armed).toBe(false);

    // Q62 Separate Slate vs hard-blocked PL comms
    const { setTalk } = useOutputMatrixStore.getState();
    const open = () => {
      const { slateActive, privateLineActive } = useOutputMatrixStore.getState().matrix;
      return [slateActive, privateLineActive];
    };
    void setTalk('slate', true);
    expect(open()).toEqual([true, false]);
    void setTalk('private_line', true);
    expect(open()).toEqual([false, true]);
    void setTalk('slate', false);
    expect(open()).toEqual([false, true]);
    void setTalk('private_line', false);
    expect(open()).toEqual([false, false]);
  });

  it('keeps an own track template after a restart and in a profile file', async () => {
    useTracksStore.getState().saveCurrentAsTemplate('MY CART');
    const json = exportResonateProfileJson();
    vi.resetModules();
    const restarted = await import('../stores/tracksStore');
    const names = (s: { templates: { name: string }[] }) => s.templates.map((t) => t.name);
    expect(names(restarted.useTracksStore.getState())).toContain('MY CART');

    useTracksStore.setState({ templates: [] });
    expect(importResonateProfileJson(json)).toBe(true);
    expect(names(useTracksStore.getState())).toContain('MY CART');
    window.localStorage.removeItem('resonate.trackTemplates.v1');
  });

  it('computes scene steppers, Q25 new roll, Q13 expanded meter scale, and Q59 profile JSON', () => {
    expect(stepSceneLetter('12A')).toBe('12B');
    expect(stepSceneLetter('12Z')).toBe('12AA');
    expect(stepSceneNumber('12B')).toBe('13');

    triggerNewRollAction();
    expect(useSlateStore.getState().roll).toBe('S002');

    // Q13: -24 dBFS sits at 40% so -24..0 dBFS spans 60% of meter width
    expect(broadcastScaleNorm(-60)).toBeCloseTo(0, 4);
    expect(broadcastScaleNorm(-24)).toBeCloseTo(0.4, 4);
    expect(broadcastScaleNorm(0)).toBeCloseTo(1.0, 4);

    useLayoutStore.getState().setTheme('sun');
    useLayoutStore.getState().setUiScale(115);
    const json = exportResonateProfileJson();
    useLayoutStore.getState().setTheme('dark');
    useLayoutStore.getState().setUiScale(100);
    expect(importResonateProfileJson(json)).toBe(true);
    expect(useLayoutStore.getState().theme).toBe('sun');
    expect(useLayoutStore.getState().uiScale).toBe(115);
  });
});
