import { describe, expect, it } from 'vitest';
import { buildFollowSteps, initialFollowState, nextSpeakerLabel, stepFollow, type FollowState } from '../ipc/autoFollow';
import type { SidesSceneItem } from '../ipc/intelligenceTypes';
import type { TrackInfo } from '../ipc/types';

const track = (index: number, name: string) => ({ index, number: index + 1, name }) as TrackInfo;
const tracks = [track(0, 'BOOM'), track(4, 'LAV JUNE'), track(5, 'LAV MARA')];
const block = (character: string) => ({ character, parenthetical: null, lines: ['x'], revised: false, takeLinks: [] });
const scene = {
  sceneNumber: '14',
  heading: "INT. JUNE'S TRUCK - LATER",
  revised: false,
  elements: [
    { id: 'a1', kind: 'action', text: 'Heater roaring.', revised: false },
    { id: 'd1', kind: 'dialogue', block: block('MARA') },
    { id: 'd2', kind: 'dialogue', block: block('JUNE') },
    { id: 'd3', kind: 'dialogue', block: block('MARA') },
    { id: 'd4', kind: 'dialogue', block: block('JUNE') },
    { id: 'a2', kind: 'action', text: 'She looks away.', revised: false },
    { id: 'd5', kind: 'dialogue', block: block('JUNE') },
  ],
} as unknown as SidesSceneItem;

/** Feed `ms` of meter frames where `talker` (track index or null) speaks over the others. */
function run(state: FollowState, talker: number | null, ms: number): FollowState {
  const steps = buildFollowSteps(scene, tracks);
  let s = state;
  for (let t = 0; t < ms; t += 50) {
    const rms = Array.from({ length: 16 }, () => -70);
    rms[0] = -30; // boom hears everyone; it is not bound to a character
    if (talker !== null) {
      rms[talker] = -24;
      for (const other of [4, 5]) if (other !== talker) rms[other] = -40; // bleed
    }
    s = stepFollow(s, steps, rms, 50);
  }
  return s;
}

describe('meter-driven sides auto-follow', () => {
  it('binds speeches to lav tracks by character name', () => {
    const steps = buildFollowSteps(scene, tracks);
    expect(steps.map((s) => s.elementId)).toEqual(['d1', 'd2', 'd3', 'd4', 'd5']);
    expect(steps[0].trackIndices).toEqual([5]);
    expect(nextSpeakerLabel(steps, 0, tracks).label).toBe('NEXT: CH 05 JUNE');
  });

  it('follows the conversation as each lav takes over', () => {
    let s = initialFollowState();
    s = run(s, 5, 1200); // MARA speaks d1
    expect(s.stepIdx).toBe(0);
    s = run(s, null, 600);
    s = run(s, 4, 900); // JUNE answers -> d2
    expect(s.stepIdx).toBe(1);
    s = run(s, 5, 900); // MARA -> d3 (no pause needed: lav dominance switches)
    expect(s.stepIdx).toBe(2);
    s = run(s, null, 300);
    s = run(s, 4, 900); // JUNE -> d4
    expect(s.stepIdx).toBe(3);
    s = run(s, null, 3000); // action beat, then JUNE again -> d5
    s = run(s, 4, 900);
    expect(s.stepIdx).toBe(4);
  });

  it('a pause inside a speech does not skip the next speaker', () => {
    let s = initialFollowState();
    s = run(s, 5, 900); // MARA d1
    s = run(s, 4, 900); // JUNE d2
    s = run(s, null, 800); // JUNE pauses mid-speech...
    s = run(s, 4, 900); // ...and carries on: still d2
    expect(s.stepIdx).toBe(1);
    s = run(s, 5, 900); // MARA d3
    expect(s.stepIdx).toBe(2);
  });

  it('ignores short blips and level below threshold', () => {
    let s = initialFollowState();
    s = run(s, 5, 900);
    s = run(s, 4, 100); // 100 ms cough on JUNE's lav: below attack time
    s = run(s, 5, 500);
    expect(s.stepIdx).toBe(0);
  });
});
