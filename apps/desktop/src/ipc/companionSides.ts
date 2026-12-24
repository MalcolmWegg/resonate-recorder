import { listen } from '@tauri-apps/api/event';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useSlateStore } from '../stores/slateStore';
import { useTracksStore } from '../stores/tracksStore';
import { anchorFor } from './cueAnchors';
import { invokeBridge, isTauriRuntime } from './daemonClient';
import type { PinnedCueItem, SidesDialogueBlock, SidesDocumentItem, SidesSceneItem } from './intelligenceTypes';
import { WINDOW_ORIGIN } from './sidesSession';
import { channelPill, trackColor, trackForCharacter } from './sidesTrackColor';
import type { TrackInfo } from './types';

/** Mirrors `rr_control::CompanionSidesLine` (snake_case on the wire). */
export interface CompanionSidesLine {
  id: string;
  kind: 'action' | 'dialogue' | 'dual_dialogue';
  character: string | null;
  channel_pill: string | null;
  color_hex: string | null;
  parenthetical: string | null;
  text: string;
  secondary_character: string | null;
  secondary_channel_pill: string | null;
  secondary_color_hex: string | null;
  secondary_parenthetical: string | null;
  secondary_text: string | null;
  revised: boolean;
}

export interface CompanionPinnedCue {
  id: string;
  scene_number: string;
  element_id: string;
  text: string;
  color: string;
  author: string;
}

export interface CompanionSidesSync {
  scene_number: string;
  heading: string;
  revision_color: string;
  active_element_id: string | null;
  next_speaker_label: string | null;
  lines: CompanionSidesLine[];
  cues: CompanionPinnedCue[];
}

/** The scene on screen: the one the actors are heard in, then the one picked by hand, then the slate's, then the first. */
export function resolveActiveScene(doc: SidesDocumentItem, manualScene: string | null, slateScene: string, heardScene: string | null = null): SidesSceneItem | null {
  const manual = manualScene ? doc.scenes.find((sc) => sc.sceneNumber === manualScene) : undefined;
  const slate = doc.scenes.find((sc) => sc.sceneNumber.toUpperCase() === slateScene.toUpperCase());
  const heard = heardScene ? doc.scenes.find((sc) => sc.sceneNumber === heardScene) : undefined;
  return heard ?? manual ?? slate ?? doc.scenes[0] ?? null;
}

function side(block: SidesDialogueBlock | undefined, tracks: TrackInfo[]) {
  if (!block) return { character: null, pill: null, color: null, paren: null, text: null };
  const track = trackForCharacter(block.character, tracks);
  return {
    character: block.character,
    pill: channelPill(track),
    color: trackColor(track),
    paren: block.parenthetical ?? null,
    text: block.lines.join('\n'),
  };
}

export interface CompanionInputs {
  sidesDoc: SidesDocumentItem;
  sidesManualScene: string | null;
  sidesHeardScene?: string | null;
  activeElementId: string | null;
  nextSpeakerLabel: string | null;
  pinnedCues: PinnedCueItem[];
}

export function buildCompanionSides(intel: CompanionInputs, slateScene: string, tracks: TrackInfo[]): CompanionSidesSync {
  const scene = resolveActiveScene(intel.sidesDoc, intel.sidesManualScene, slateScene, intel.sidesHeardScene);
  if (!scene) {
    return { scene_number: '', heading: '', revision_color: '', active_element_id: null, next_speaker_label: null, lines: [], cues: [] };
  }
  const lines = scene.elements.map((el): CompanionSidesLine => {
    const a = side(el.kind === 'dual_dialogue' ? el.left : el.block, tracks);
    const b = side(el.kind === 'dual_dialogue' ? el.right : undefined, tracks);
    return {
      id: el.id,
      kind: el.kind,
      character: a.character,
      channel_pill: a.pill,
      color_hex: a.color,
      parenthetical: a.paren,
      text: el.kind === 'action' ? (el.text ?? '') : (a.text ?? ''),
      secondary_character: b.character,
      secondary_channel_pill: b.pill,
      secondary_color_hex: b.color,
      secondary_parenthetical: b.paren,
      secondary_text: b.text,
      // Imported dialogue carries the flag on its block, not always on the element.
      revised: Boolean(el.revised || el.block?.revised || el.left?.revised || el.right?.revised),
    };
  });
  const ids = new Set(lines.map((l) => l.id));
  return {
    scene_number: scene.sceneNumber,
    heading: scene.heading,
    revision_color: intel.sidesDoc.revisionColor,
    active_element_id: intel.activeElementId && ids.has(intel.activeElementId) ? intel.activeElementId : null,
    next_speaker_label: intel.nextSpeakerLabel,
    lines,
    cues: intel.pinnedCues
      .filter((c) => c.sceneNumber === scene.sceneNumber && ids.has(c.elementId))
      .map((c) => ({ id: c.id, scene_number: c.sceneNumber, element_id: c.elementId, text: c.text, color: c.color, author: c.author })),
  };
}

/** Cues pinned on a tablet, added to the drawer once (same id, so they sync back unchanged). */
export function mergeTabletCues(existing: PinnedCueItem[], incoming: CompanionPinnedCue[], doc: SidesDocumentItem): PinnedCueItem[] {
  const have = new Set(existing.map((c) => c.id));
  const added = incoming
    .filter((c) => !have.has(c.id))
    .map((c): PinnedCueItem => {
      const el = doc.scenes.find((s) => s.sceneNumber === c.scene_number)?.elements.find((e) => e.id === c.element_id);
      return { id: c.id, sceneNumber: c.scene_number, elementId: c.element_id, text: c.text, color: c.color, author: c.author, anchorText: el ? anchorFor(el) : undefined };
    });
  return added.length ? [...existing, ...added] : existing;
}

/** Main window only: keep the LAN companion on the live scene and take tablet cues in. */
export function startCompanionSidesSync(): () => void {
  if (!isTauriRuntime() || WINDOW_ORIGIN !== 'main') return () => undefined;
  let last = '';
  let timer: ReturnType<typeof setTimeout> | null = null;
  const push = () => {
    timer = null;
    const sides = buildCompanionSides(useIntelligenceStore.getState(), useSlateStore.getState().scene, useTracksStore.getState().tracks);
    const json = JSON.stringify(sides);
    if (json === last) return;
    last = json;
    void invokeBridge('push_companion_sides', { sides }).catch((err: unknown) => {
      last = '';
      console.warn('LAN companion: sides push failed', err);
    });
  };
  const schedule = () => { if (!timer) timer = setTimeout(push, 120); };
  const offs = [useIntelligenceStore.subscribe(schedule), useSlateStore.subscribe(schedule), useTracksStore.subscribe(schedule)];
  let unlisten: (() => void) | null = null;
  let stopped = false;
  void listen<CompanionPinnedCue[]>('companion-cues-pinned', (ev) => {
    const s = useIntelligenceStore.getState();
    const next = mergeTabletCues(s.pinnedCues, ev.payload ?? [], s.sidesDoc);
    if (next !== s.pinnedCues) useIntelligenceStore.setState({ pinnedCues: next });
  }).then((u) => { if (stopped) u(); else unlisten = u; });
  push();
  return () => {
    stopped = true;
    if (timer) clearTimeout(timer);
    offs.forEach((off) => off());
    unlisten?.();
  };
}
