import { create } from 'zustand';
import { markFalseTakeAction } from './actions';
import { useTransportStore } from './transportStore';

/** While recording, the second press has to come within this time. */
export const FALSE_AGAIN_MS = 3000;

/** FALSE TAKE was pressed once while recording: the key and the strip ask for the second press. */
export const useFalseHint = create<{ asking: boolean }>(() => ({ asking: false }));

let ends: ReturnType<typeof setTimeout> | undefined;

function ask(asking: boolean): void {
  clearTimeout(ends);
  useFalseHint.setState({ asking });
  if (asking) ends = setTimeout(() => useFalseHint.setState({ asking: false }), FALSE_AGAIN_MS);
}

/** FALSE TAKE also ends a take in progress, so then it needs two presses, as Space does. */
export function pressFalseTake(): void {
  const rolling = useTransportStore.getState().transport === 'recording';
  if (rolling && !useFalseHint.getState().asking) {
    ask(true);
    return;
  }
  ask(false);
  void markFalseTakeAction();
}

// A question about the last take is not an answer about the next one.
useTransportStore.subscribe((now, before) => {
  if (now.transport !== before.transport) ask(false);
});
