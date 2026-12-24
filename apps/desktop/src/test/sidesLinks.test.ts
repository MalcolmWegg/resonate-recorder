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

describe('take links inside a long phrase', () => {
  const said = "Turn the heater down. You're going to say it. I'm not going to say anything.".split(' ');
  const long = (timecodes: boolean): TakeTranscriptItem => {
    const tr = take(1, [said.join(' ')]);
    tr.segments[0].words = said.map((text, i) => ({ text, startSec: i, endSec: i + 0.5, ...(timecodes ? { timecode: `01:00:${String(i).padStart(2, '0')}:00` } : {}) }));
    return tr;
  };
  const base = doc([line('el-1', 'MARA', "You're going to say it."), line('el-2', 'JUNE', "I'm not going to say anything.")]);

  it('starts at the first word of the line, with the timecode of that word', () => {
    const [a, b] = linkTranscript(base, long(true)).scenes[0].elements;
    expect(a.block?.takeLinks).toEqual([{ takeId: 't1', takeLabel: 'T01', timecode: '01:00:04:00', offsetSec: 4 }]);
    expect(b.block?.takeLinks[0]).toMatchObject({ timecode: '01:00:09:00', offsetSec: 9 });
  });

  it('corrects a link saved before, and never mixes two places', () => {
    const old = linkTranscript(base, long(false));
    expect(old.scenes[0].elements[1].block?.takeLinks[0]).toMatchObject({ timecode: '01:00:00:00', offsetSec: 0 });
    const now = linkTranscript(old, long(true));
    expect(now.scenes[0].elements[1].block?.takeLinks).toEqual([{ takeId: 't1', takeLabel: 'T01', timecode: '01:00:09:00', offsetSec: 9 }]);
    expect(linkTranscript(now, long(true))).toBe(now);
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
