import { create } from 'zustand';
import { startRecordingAction, stopRecordingAction } from './actions';
import { useTransportStore } from './transportStore';

/** Two taps of Space within this time stop a take. */
export const DOUBLE_TAP_MS = 600;
const HINT_MS = 2000;

/** One tap was made while recording: the screen says that it takes two. */
export const useSpaceHint = create<{ shown: boolean }>(() => ({ shown: false }));

let firstTap: number | null = null;
let hintEnds: ReturnType<typeof setTimeout> | undefined;

function hint(shown: boolean): void {
  clearTimeout(hintEnds);
  useSpaceHint.setState({ shown });
  if (shown) hintEnds = setTimeout(() => useSpaceHint.setState({ shown: false }), HINT_MS);
}

/** One tap records; a take in progress needs two, so that nobody ends it by accident. */
export function spaceTap(at: number): void {
  if (useTransportStore.getState().transport !== 'recording') {
    firstTap = null;
    hint(false);
    void startRecordingAction();
    return;
  }
  // `at` is when the key went down, so a busy computer does not make two taps look slow.
  if (firstTap !== null && at - firstTap <= DOUBLE_TAP_MS) {
    firstTap = null;
    hint(false);
    void stopRecordingAction();
    return;
  }
  firstTap = at;
  hint(true);
}
