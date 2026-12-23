/**
 * SLATE and PRIVATE LINE keys (Q62: push-to-talk or latch). A short press latches the mic open
 * until the next press; holding the key talks only while it is held.
 */
import { useOutputMatrixStore, type TalkKeyId } from './outputMatrixStore';
import { useTransportStore } from './transportStore';

export const HOLD_MS = 350;
const TALK_REFUSED = 'TALKBACK';

let sending: Promise<void> = Promise.resolve();
const held = new Map<TalkKeyId, { wasOpen: boolean; since: number }>();

export function isTalkOpen(key: TalkKeyId): boolean {
  const { slateActive, privateLineActive } = useOutputMatrixStore.getState().matrix;
  return key === 'slate' ? slateActive : privateLineActive;
}

/** One at a time: a release must never overtake its press and leave the mic open. */
function setTalk(key: TalkKeyId, active: boolean): void {
  sending = sending.then(() => sendTalk(key, active));
}

async function sendTalk(key: TalkKeyId, active: boolean): Promise<void> {
  const { pushBanner, dismissBanner } = useTransportStore.getState();
  try {
    await useOutputMatrixStore.getState().setTalk(key, active);
    if (active) dismissBanner(TALK_REFUSED);
  } catch (err) {
    pushBanner({
      id: `b-${TALK_REFUSED}`,
      severity: 'WARNING',
      code: TALK_REFUSED,
      message: String(err),
    });
  }
}

export function pressTalk(key: TalkKeyId): void {
  if (held.has(key)) return; // the keyboard repeats a held key
  const wasOpen = isTalkOpen(key);
  held.set(key, { wasOpen, since: Date.now() });
  if (!wasOpen) setTalk(key, true);
}

export function releaseTalk(key: TalkKeyId): void {
  const press = held.get(key);
  if (!press) return;
  held.delete(key);
  if (press.wasOpen || Date.now() - press.since >= HOLD_MS) setTalk(key, false);
}

/** The window lost the keyboard or pointer mid-press: a held mic must never stay open. */
export function dropHeldTalk(): void {
  for (const key of [...held.keys()]) {
    held.delete(key);
    setTalk(key, false);
  }
}
