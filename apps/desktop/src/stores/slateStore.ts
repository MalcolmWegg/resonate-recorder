import { create } from 'zustand';
import { remember, remembered } from './remember';

export type KeypadTarget =
  | { kind: 'slate_scene' }
  | { kind: 'slate_take' }
  | { kind: 'take_scene'; takeId: string }
  | { kind: 'take_number'; takeId: string };

export function stepSceneLetter(scene: string): string {
  const m = scene.trim().match(/^(\d+)([A-Z]*)$/i);
  if (!m) return `${scene}A`;
  const num = m[1];
  const letters = m[2].toUpperCase();
  if (!letters) return `${num}A`;
  const chars = letters.split('');
  let idx = chars.length - 1;
  while (idx >= 0) {
    if (chars[idx] !== 'Z') {
      chars[idx] = String.fromCharCode(chars[idx].charCodeAt(0) + 1);
      return `${num}${chars.join('')}`;
    }
    chars[idx] = 'A';
    idx -= 1;
  }
  return `${num}A${chars.join('')}`;
}

export function stepSceneNumber(scene: string): string {
  const m = scene.trim().match(/^(\d+)/);
  if (!m) return '1';
  return String(Number(m[1]) + 1);
}

export function stepScenePrev(scene: string): string {
  const m = scene.trim().match(/^(\d+)([A-Z]*)$/i);
  if (!m) return '1';
  const letters = m[2].toUpperCase();
  if (!letters) return String(Math.max(1, Number(m[1]) - 1));
  // The letter goes back first: a wrong +A can be taken back. AB -> AA, AA -> Z, A -> none.
  let n = [...letters].reduce((sum, c) => sum * 26 + c.charCodeAt(0) - 64, 0) - 1;
  let back = '';
  for (; n > 0; n = Math.floor((n - 1) / 26)) {
    back = String.fromCharCode(65 + ((n - 1) % 26)) + back;
  }
  return `${m[1]}${back}`;
}

export function nextRollCode(roll: string): string {
  const m = roll.trim().match(/^([A-Z]*)(\d+)$/i);
  if (!m) return 'S002';
  const prefix = m[1].toUpperCase() || 'S';
  const width = Math.max(3, m[2].length);
  return `${prefix}${String(Number(m[2]) + 1).padStart(width, '0')}`;
}

interface SlateStoreState {
  project: string;
  roll: string;
  scene: string;
  take: number;
  wildArmed: boolean;
  notes: string;
  noteBank: string[];
  keypadOpen: boolean;
  keypadTarget: KeypadTarget | null;
  keypadInitial: string;
  setProject: (project: string) => void;
  setRoll: (roll: string) => void;
  setScene: (scene: string) => void;
  setTake: (take: number) => void;
  incTake: () => void;
  decTake: () => void;
  stepLetter: () => void;
  stepNumber: () => void;
  stepPrev: () => void;
  toggleWildArmed: () => void;
  setWildArmed: (armed: boolean) => void;
  setNotes: (notes: string) => void;
  appendNotePhrase: (phrase: string) => void;
  setNoteBank: (bank: string[]) => void;
  openKeypad: (target: KeypadTarget, initial: string) => void;
  closeKeypad: () => void;
}

const NOTES_KEY = 'resonate.noteBank.v1';

export const useSlateStore = create<SlateStoreState>((set) => ({
  project: 'UNTITLED_SHOW',
  roll: 'S001',
  scene: '1',
  take: 1,
  wildArmed: false,
  notes: '',
  noteBank: remembered(NOTES_KEY, [
    'Clean boom',
    'Plane overhead',
    'Clothing rustle on Lav',
    'HVAC hum in BG',
    'Overlap dialogue',
    'Good for ADR alt',
    'Room tone',
    'RF hit Ch5',
  ]),
  keypadOpen: false,
  keypadTarget: null,
  keypadInitial: '',
  setProject: (project) => set({ project }),
  setRoll: (roll) => set({ roll }),
  setScene: (scene) => set({ scene: scene.trim() || '1' }),
  setTake: (take) => set({ take: Math.max(1, Math.floor(take)) }),
  incTake: () => set((s) => ({ take: s.take + 1 })),
  decTake: () => set((s) => ({ take: Math.max(1, s.take - 1) })),
  stepLetter: () => set((s) => ({ scene: stepSceneLetter(s.scene), take: 1 })),
  stepNumber: () => set((s) => ({ scene: stepSceneNumber(s.scene), take: 1 })),
  stepPrev: () => set((s) => ({ scene: stepScenePrev(s.scene), take: 1 })),
  toggleWildArmed: () => set((s) => ({ wildArmed: !s.wildArmed })),
  setWildArmed: (wildArmed) => set({ wildArmed }),
  setNotes: (notes) => set({ notes }),
  appendNotePhrase: (phrase) =>
    set((s) => ({
      notes: s.notes.trim() ? `${s.notes.trim()}; ${phrase}` : phrase,
    })),
  setNoteBank: (noteBank) => {
    set({ noteBank });
    remember(NOTES_KEY, noteBank);
  },
  openKeypad: (keypadTarget, keypadInitial) =>
    set({ keypadOpen: true, keypadTarget, keypadInitial }),
  closeKeypad: () => set({ keypadOpen: false, keypadTarget: null }),
}));
