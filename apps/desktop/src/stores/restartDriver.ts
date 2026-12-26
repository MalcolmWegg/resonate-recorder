import { create } from 'zustand';
import { cmdRestartAudioDriver } from '../ipc/commands';
import { useTransportStore } from './transportStore';

/** In a take it costs a third of a second of sound, so then a second press has to come within this time. */
export const RESTART_AGAIN_MS = 3000;

export const useRestartHint = create<{ asking: boolean }>(() => ({ asking: false }));

let ends: ReturnType<typeof setTimeout> | undefined;

function ask(asking: boolean): void {
  clearTimeout(ends);
  useRestartHint.setState({ asking });
  if (asking) ends = setTimeout(() => useRestartHint.setState({ asking: false }), RESTART_AGAIN_MS);
}

/** The sound is robotic, crackles or is on the wrong channels: close the driver and start it again. */
export function pressRestartDriver(): void {
  const rolling = useTransportStore.getState().transport === 'recording';
  if (rolling && !useRestartHint.getState().asking) {
    ask(true);
    return;
  }
  ask(false);
  void cmdRestartAudioDriver().catch((e) =>
    useTransportStore.getState().pushBanner({
      id: 'b-DRIVER_RESTART',
      code: 'DRIVER_RESTART',
      severity: 'WARNING',
      message: `The driver was not restarted: ${String(e)}`,
    }),
  );
}
