import { afterEach, describe, expect, it, vi } from 'vitest';

const invoked: Array<{ cmd: string; args: unknown }> = [];
let tabletCueHandler: ((ev: { payload: unknown }) => void) | null = null;

vi.mock('../ipc/daemonClient', async (orig) => ({
  ...(await orig<typeof import('../ipc/daemonClient')>()),
  isTauriRuntime: () => true,
  invokeBridge: vi.fn(async (cmd: string, args: unknown) => { invoked.push({ cmd, args }); return null; }),
}));
vi.mock('@tauri-apps/api/event', () => ({
  emit: vi.fn(async () => undefined),
  listen: vi.fn(async (name: string, cb: (ev: { payload: unknown }) => void) => {
    if (name === 'companion-cues-pinned') tabletCueHandler = cb;
    return () => undefined;
  }),
}));

import { buildCompanionSides, startCompanionSidesSync, type CompanionSidesSync } from '../ipc/companionSides';
import type { SidesDocumentItem } from '../ipc/intelligenceTypes';
import type { TrackInfo } from '../ipc/types';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useSlateStore } from '../stores/slateStore';
import { useTracksStore } from '../stores/tracksStore';

const block = (character: string, lines: string[], parenthetical?: string) => ({ character, lines, parenthetical, revised: false, takeLinks: [] });
const DOC: SidesDocumentItem = {
  title: 'LOW TIDE', revisionColor: 'Pink', twoUpDetected: false, watermarksStripped: 0, rawPdfAvailable: false,
  scenes: [
    { sceneNumber: '3', heading: 'EXT. PIER - DAY', revised: false, elements: [{ id: 'el-0001', kind: 'action', text: 'Gulls.', revised: false }] },
    {
      sceneNumber: '12', heading: 'INT. FERRY DECK - NIGHT', revised: true, elements: [
        { id: 'el-0010', kind: 'action', text: 'Rain hammers the rail.', revised: false },
        { id: 'el-0011', kind: 'dialogue', block: block('MARA', ['Tie it off.', 'Now.'], 'shouting'), revised: true },
        { id: 'el-0012', kind: 'dual_dialogue', left: block('MARA', ['Go!']), right: block('JONAH', ['I am!']), revised: false },
        // As imported from a PDF: the revision flag only on the block.
        { id: 'el-0013', kind: 'dialogue', block: { ...block('JONAH', ['Fine.']), revised: true } } as unknown as SidesDocumentItem['scenes'][number]['elements'][number],
      ],
    },
  ],
};
const track = (index: number, name: string): TrackInfo => ({
  index, number: index + 1, name, role: 'ISO', colorGroup: 'default', armed: false, solo: false, pfl: false, mute: false,
  stereoLinkedNext: false, gainDb: 0, pan: 0, duganMode: 'off' as TrackInfo['duganMode'], duganWeightDb: 0, duganGrDb: 0, inputSource: index, ltcChannel: false,
});
const TRACKS = [track(0, 'MIX L'), track(1, 'MARA LAV'), track(2, 'JONAH LAV')];

const cue = { id: 'cue-1', sceneNumber: '12', elementId: 'el-0011', text: 'door slam', color: '#FFB000', author: 'Mixer' };

describe('companion sides snapshot', () => {
  it('builds the slate scene with lav colours, channel pills, dual dialogue and its cues', () => {
    const s = buildCompanionSides(
      { sidesDoc: DOC, sidesManualScene: null, activeElementId: 'el-0011', nextSpeakerLabel: 'NEXT: CH 02 CH 03 MARA + JONAH', pinnedCues: [cue, { ...cue, id: 'cue-2', sceneNumber: '3', elementId: 'el-0001' }] },
      '12', TRACKS,
    );
    expect(s.scene_number).toBe('12');
    expect(s.heading).toBe('INT. FERRY DECK - NIGHT');
    expect(s.active_element_id).toBe('el-0011');
    expect(s.lines[0]).toMatchObject({ kind: 'action', text: 'Rain hammers the rail.', character: null });
    expect(s.lines[1]).toMatchObject({ character: 'MARA', channel_pill: 'CH 02', color_hex: '#2E7D32', parenthetical: 'shouting', text: 'Tie it off.\nNow.', revised: true });
    expect(s.lines[2]).toMatchObject({ kind: 'dual_dialogue', character: 'MARA', secondary_character: 'JONAH', secondary_channel_pill: 'CH 03', secondary_color_hex: '#E65100', secondary_text: 'I am!' });
    expect(s.lines[3]).toMatchObject({ character: 'JONAH', revised: true });
    expect(s.lines.every((l) => typeof l.revised === 'boolean')).toBe(true);
    expect(s.cues.map((c) => c.id)).toEqual(['cue-1']);
  });

  it('follows a manual scene pick and drops a cursor that is not in the scene', () => {
    const s = buildCompanionSides({ sidesDoc: DOC, sidesManualScene: '3', activeElementId: 'el-0011', nextSpeakerLabel: null, pinnedCues: [] }, '12', TRACKS);
    expect(s.scene_number).toBe('3');
    expect(s.active_element_id).toBeNull();
  });
});

describe('companion sides push', () => {
  let stop: (() => void) | null = null;
  afterEach(() => { stop?.(); vi.useRealTimers(); invoked.length = 0; });

  it('pushes the live sides to the companion on scene, line and cue changes, and takes tablet cues in', async () => {
    vi.useFakeTimers();
    useTracksStore.setState({ tracks: TRACKS });
    useSlateStore.setState({ scene: '12' });
    useIntelligenceStore.setState({ sidesDoc: DOC, sidesManualScene: null, activeElementId: 'el-0010', nextSpeakerLabel: null, pinnedCues: [] });
    stop = startCompanionSidesSync();
    const pushes = () => invoked.filter((i) => i.cmd === 'push_companion_sides').map((i) => (i.args as { sides: CompanionSidesSync }).sides);
    expect(pushes().at(-1)?.scene_number).toBe('12');

    useIntelligenceStore.setState({ activeElementId: 'el-0011', nextSpeakerLabel: 'NEXT: CH 02 CH 03 MARA + JONAH' });
    await vi.advanceTimersByTimeAsync(200);
    expect(pushes().at(-1)).toMatchObject({ active_element_id: 'el-0011', next_speaker_label: 'NEXT: CH 02 CH 03 MARA + JONAH' });

    const count = pushes().length;
    useIntelligenceStore.setState({ sidesZoomPct: 140 });
    await vi.advanceTimersByTimeAsync(200);
    expect(pushes().length).toBe(count);

    useIntelligenceStore.getState().pinScriptCue('12', 'el-0012', 'watch the boom shadow');
    await vi.advanceTimersByTimeAsync(200);
    expect(pushes().at(-1)?.cues.map((c) => c.text)).toEqual(['watch the boom shadow']);

    await vi.runAllTimersAsync();
    tabletCueHandler?.({ payload: [{ id: 'cue-ipad', scene_number: '12', element_id: 'el-0011', text: 'plane overhead', color: '#FFB000', author: 'Boom Op' }] });
    const drawer = useIntelligenceStore.getState().pinnedCues;
    expect(drawer.find((c) => c.id === 'cue-ipad')).toMatchObject({ author: 'Boom Op', text: 'plane overhead', anchorText: expect.stringContaining('mara') });

    useSlateStore.setState({ scene: '3' });
    await vi.advanceTimersByTimeAsync(200);
    expect(pushes().at(-1)?.scene_number).toBe('3');
  });
});
