import { invoke } from '@tauri-apps/api/core';
import { isTauriRuntime } from '../../ipc/daemonClient';
import { useTransportStore } from '../../stores/transportStore';

const CODE = 'TALKBACK';

async function beep(): Promise<void> {
  const { pushBanner, dismissBanner } = useTransportStore.getState();
  try {
    if (!isTauriRuntime()) throw new Error('only in the app');
    await invoke('sync_beep');
    dismissBanner(CODE);
  } catch (err) {
    pushBanner({ id: `b-${CODE}`, severity: 'WARNING', code: CODE, message: `NO SYNC BEEP: ${String(err)}` });
  }
}

/** A frame of tone on all tracks and in all ears, to line up a camera that started late. */
export function SyncBeepKey({ className = '' }: { className?: string }) {
  return (
    <button
      type="button"
      onClick={() => void beep()}
      title="One frame of 1 kHz at -12 dB on all tracks except timecode, on the mix, both IFBs and the headphones"
      className={`hw-key min-h-[44px] px-3 text-[11px] font-mono font-bold text-text-secondary ${className}`}
    >
      SYNC BEEP
    </button>
  );
}
