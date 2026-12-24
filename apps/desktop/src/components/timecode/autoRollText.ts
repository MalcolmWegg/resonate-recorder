import type { AutoRollPhase } from '../../ipc/types';

const RED = 'border-status-rec text-status-rec';
const AMBER = 'border-status-warn text-status-warn';
const ACCENT = 'border-status-accent text-status-accent';

/** Beside the timecode, wherever AUTO-ROLL is switched on. */
export const AUTO_ROLL_BADGE: Record<AutoRollPhase, { text: string; colour: string } | null> = {
  off: null,
  armed: { text: 'AUTO-ROLL ARMED', colour: ACCENT },
  no_input: { text: 'AUTO-ROLL: NO LTC', colour: AMBER },
  runs_already: { text: 'AUTO-ROLL WAITS', colour: AMBER },
  rolling: { text: 'AUTO-ROLL', colour: RED },
  stopping: { text: 'AUTO-ROLL STOPS', colour: AMBER },
  by_hand: { text: 'REC BY HAND', colour: RED },
};

export const AUTO_ROLL_HELP: Record<AutoRollPhase, string> = {
  off: "Records when the camera's timecode starts, and stops 2 s after it stops.",
  armed: 'Armed. The take begins at the first frame of the next timecode start, with the pre-roll before it.',
  no_input: 'No input is patched to the LTC track, so nothing can start it.',
  runs_already: 'Timecode is running already. It rolls at the next start; press REC to roll now.',
  rolling: 'Rolling by timecode. STOP works as always.',
  stopping: 'The timecode has stopped. If it does not come back within 2 s, the take ends.',
  by_hand: 'This take was begun by hand, so only you end it.',
};
