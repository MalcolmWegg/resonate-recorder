import type { SidesDialogueBlock, SidesSceneItem } from './intelligenceTypes';
import type { TrackInfo } from './types';

/**
 * Live Sides auto-follow driven by the lav meters the UI already receives (no extra audio
 * work, nothing on the record path). Each speech is bound to the tracks whose names contain
 * its character (e.g. "LAV JUNE" for JUNE). When a bound lav starts talking - clearly
 * louder than the other lavs - the script moves to that character's next speech.
 */
export interface FollowStep {
  elementId: string;
  characters: string[];
  trackIndices: number[];
}

export interface FollowState {
  stepIdx: number;
  /** The current step's speaker has been heard (so the next onset may advance). */
  heard: boolean;
  /** Per-track continuous loud time (ms) and quiet time (ms). */
  hotMs: Record<number, number>;
  quietMs: Record<number, number>;
  /** Silence (ms) on each track just before its current burst of speech. */
  gapMs: Record<number, number>;
  /** Tracks currently counted as talking (onset already handled). */
  talking: number[];
}

export const FOLLOW_THRESHOLD_DBFS = -42;
export const FOLLOW_DOMINANCE_DB = 6;
export const FOLLOW_ATTACK_MS = 200;
export const FOLLOW_RELEASE_MS = 500;
export const FOLLOW_SAME_SPEAKER_GAP_MS = 2500;
const LOOKAHEAD = 4;

export function tracksForCharacter(character: string, tracks: TrackInfo[]): number[] {
  const name = character.toUpperCase().trim();
  const first = name.split(/\s+/)[0] ?? '';
  const exact = tracks.filter((t) => t.name.toUpperCase().includes(name));
  const hits = exact.length > 0 ? exact : tracks.filter((t) => first.length > 1 && t.name.toUpperCase().includes(first));
  return hits.map((t) => t.index);
}

export function buildFollowSteps(scene: SidesSceneItem | null, tracks: TrackInfo[]): FollowStep[] {
  if (!scene) return [];
  const steps: FollowStep[] = [];
  for (const el of scene.elements) {
    const blocks = el.kind === 'action' ? [] : [el.block, el.left, el.right];
    const chars = blocks.filter((b): b is SidesDialogueBlock => Boolean(b)).map((b) => b.character);
    if (chars.length === 0) continue;
    steps.push({ elementId: el.id, characters: chars, trackIndices: chars.flatMap((c) => tracksForCharacter(c, tracks)) });
  }
  return steps;
}

export function initialFollowState(): FollowState {
  return { stepIdx: 0, heard: false, hotMs: {}, quietMs: {}, gapMs: {}, talking: [] };
}

/** Advance the follow state by one meter sample. Returns the same object when nothing moved. */
export function stepFollow(state: FollowState, steps: FollowStep[], rmsDbfs: number[], dtMs: number): FollowState {
  const bound = [...new Set(steps.flatMap((s) => s.trackIndices))];
  if (bound.length === 0 || steps.length === 0) return state;
  const hotMs = { ...state.hotMs };
  const quietMs = { ...state.quietMs };
  const gapMs = { ...state.gapMs };
  let talking = state.talking;
  const onsets: number[] = [];
  for (const t of bound) {
    const level = rmsDbfs[t] ?? -120;
    const loudestOther = Math.max(-120, ...bound.filter((o) => o !== t).map((o) => rmsDbfs[o] ?? -120));
    const speaking = level > FOLLOW_THRESHOLD_DBFS && level - loudestOther >= FOLLOW_DOMINANCE_DB;
    if (speaking && !hotMs[t]) gapMs[t] = quietMs[t] ?? Number.MAX_SAFE_INTEGER;
    hotMs[t] = speaking ? (hotMs[t] ?? 0) + dtMs : 0;
    quietMs[t] = speaking ? 0 : (quietMs[t] ?? 0) + dtMs;
    if (!talking.includes(t) && hotMs[t] >= FOLLOW_ATTACK_MS) {
      talking = [...talking, t];
      onsets.push(t);
    } else if (talking.includes(t) && quietMs[t] >= FOLLOW_RELEASE_MS) {
      talking = talking.filter((x) => x !== t);
    }
  }
  let { stepIdx, heard } = state;
  for (const t of onsets) {
    const current = steps[stepIdx];
    const sameSpeaker = Boolean(current?.trackIndices.includes(t));
    if (sameSpeaker && !heard) {
      heard = true;
      continue;
    }
    if (sameSpeaker) {
      // A pause inside a speech is not a new line. Only a long silence followed by the
      // same character's very next speech (e.g. after an action line) moves on.
      const next = steps[stepIdx + 1];
      if (next?.trackIndices.includes(t) && (gapMs[t] ?? 0) >= FOLLOW_SAME_SPEAKER_GAP_MS) {
        stepIdx += 1;
      }
      continue;
    }
    for (let j = stepIdx + 1; j < Math.min(steps.length, stepIdx + 1 + LOOKAHEAD); j += 1) {
      if (steps[j].trackIndices.includes(t)) {
        stepIdx = j;
        heard = true;
        break;
      }
    }
  }
  const changed = stepIdx !== state.stepIdx || heard !== state.heard || talking !== state.talking;
  if (!changed && onsets.length === 0) {
    state.hotMs = hotMs;
    state.quietMs = quietMs;
    state.gapMs = gapMs;
    return state;
  }
  return { stepIdx, heard, hotMs, quietMs, gapMs, talking };
}

export function nextSpeakerLabel(steps: FollowStep[], idx: number, tracks: TrackInfo[]): { tracks: number[]; label: string | null } {
  const next = steps[idx + 1];
  if (!next) return { tracks: [], label: null };
  const ch = next.trackIndices
    .map((i) => tracks.find((t) => t.index === i))
    .filter((t): t is TrackInfo => Boolean(t))
    .map((t) => `CH ${String(t.number).padStart(2, '0')}`);
  return { tracks: next.trackIndices, label: `NEXT: ${[...ch, next.characters.join(' + ')].join(' ')}` };
}
