import type { BatchEdit } from '../../ipc/batchEdit';
import type { TakeEntry } from '../../ipc/types';

export type Flag = 'leave' | 'on' | 'off';

export interface Form {
  scene: string;
  roll: string;
  notes: string;
  notesHow: 'leave' | 'replace' | 'add' | 'clear';
  circled: Flag;
  wildTrack: Flag;
  falseTake: Flag;
  /** Old name to new name. */
  names: Record<string, string>;
}

export const UNTOUCHED: Form = {
  scene: '',
  roll: '',
  notes: '',
  notesHow: 'leave',
  circled: 'leave',
  wildTrack: 'leave',
  falseTake: 'leave',
  names: {},
};

/** A take is never circled and false. */
export function withFlag(form: Form, key: 'circled' | 'wildTrack' | 'falseTake', to: Flag): Form {
  const next = { ...form, [key]: to };
  if (to !== 'on') return next;
  if (key === 'circled' && form.falseTake === 'on') next.falseTake = 'leave';
  if (key === 'falseTake' && form.circled === 'on') next.circled = 'leave';
  return next;
}

/** `null` = there is nothing to change. */
export function asRequest(form: Form, takes: TakeEntry[]): BatchEdit | null {
  const req: BatchEdit = { takeIds: takes.map((t) => t.id) };
  if (form.scene.trim()) req.scene = form.scene.trim();
  if (form.roll.trim()) req.roll = form.roll.trim();
  const notes = form.notes.trim();
  if (form.notesHow === 'clear') Object.assign(req, { notes: '', notesHow: 'replace' });
  else if (form.notesHow !== 'leave' && notes) Object.assign(req, { notes, notesHow: form.notesHow });
  for (const key of ['circled', 'wildTrack', 'falseTake'] as const) {
    if (form[key] !== 'leave') req[key] = form[key] === 'on';
  }
  const names = Object.entries(form.names)
    .map(([from, to]) => ({ from, to: to.trim() }))
    .filter((n) => n.to && n.to !== n.from);
  if (names.length) req.trackNames = names;
  return Object.keys(req).length > 1 ? req : null;
}

/** The first scene and number that more than one take will have, because of this change. */
export function sameNumber(form: Form, takes: TakeEntry[], log: TakeEntry[]): string | null {
  const [scene, roll] = [form.scene.trim(), form.roll.trim()];
  if (!scene && !roll) return null;
  const mine = new Set(takes.map((t) => t.id));
  const name = (t: TakeEntry, changed: boolean) =>
    [
      `${(changed && scene) || t.scene} T${String(t.take).padStart(2, '0')}`,
      `on roll ${(changed && roll) || t.roll}`,
    ].join(' ');
  const seen = new Set(log.filter((t) => !mine.has(t.id)).map((t) => name(t, false)));
  for (const t of takes) {
    const n = name(t, true);
    if (seen.has(n) && n !== name(t, false)) return n;
    seen.add(n);
  }
  return null;
}
