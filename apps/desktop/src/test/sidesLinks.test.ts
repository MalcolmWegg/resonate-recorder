import { describe, expect, it } from 'vitest';
import { anchorFor, remapCues } from '../ipc/cueAnchors';
import type { SidesDocumentItem, TakeTranscriptItem } from '../ipc/intelligenceTypes';
import { linkAll, linkTranscript } from '../ipc/takeLinks';

const line = (id: string, character: string, text: string) => ({
  id,
  kind: 'dialogue' as const,
  revised: false,
  block: { character, lines: [text], revised: false, takeLinks: [] },
});
const doc = (elements: ReturnType<typeof line>[]): SidesDocumentItem => ({
  title: 'LOW TIDE',
  revisionColor: 'White',
  twoUpDetected: false,
  watermarksStripped: 0,
  rawPdfAvailable: false,
  scenes: [{ sceneNumber: '14', heading: 'INT. TRUCK', revised: false, elements }],
});
const take = (n: number, texts: string[]): TakeTranscriptItem => ({
  takeId: `t${n}`,
  roll: 'S001',
  scene: '14',
  take: n,
  modelId: 'base.en',
  language: 'en',
  segments: texts.map((text, i) => ({ startSec: i * 2, endSec: i * 2 + 1.5, timecode: `01:00:0${i * 2}:00`, text, confidence: 0.9 })),
});

describe('take links', () => {
  const base = doc([line('el-1', 'MARA', "You're going to say it."), line('el-2', 'JUNE', "I'm not going to say anything.")]);

  it('links each spoken line to its segment time', () => {
    const out = linkTranscript(base, take(3, ["You're going to say it.", "I'm not going to say anything."]));
    const [a, b] = out.scenes[0].elements;
    expect(a.block?.takeLinks).toEqual([{ takeId: 't3', takeLabel: 'T03', timecode: '01:00:00:00', offsetSec: 0 }]);
    expect(b.block?.takeLinks[0].offsetSec).toBe(2);
  });

  it('skips lines that were not said and keeps the newest takes last, at most three', () => {
    const takes = [5, 1, 4, 2, 3].map((n) => take(n, ["You're going to say it."]));
    const out = linkAll(base, takes);
    expect(out.scenes[0].elements[0].block?.takeLinks.map((l) => l.takeLabel)).toEqual(['T03', 'T04', 'T05']);
    expect(out.scenes[0].elements[1].block?.takeLinks).toEqual([]);
  });
});

describe('cue anchors', () => {
  it('moves a cue to its line when a revision inserts a line before it', () => {
    const before = doc([line('el-1', 'MARA', "You're going to say it."), line('el-2', 'JUNE', "I'm not going to say anything.")]);
    const cue = { id: 'c1', sceneNumber: '14', elementId: 'el-2', text: 'BOOM', color: '#fff', author: 'Mixer', anchorText: anchorFor(before.scenes[0].elements[1]) };
    const after = doc([line('el-1', 'MARA', 'Turn the heater down.'), line('el-2', 'MARA', "You're going to say it."), line('el-3', 'JUNE', "I'm not going to say anything.")]);
    expect(remapCues([cue], after)[0].elementId).toBe('el-3');
  });
});
