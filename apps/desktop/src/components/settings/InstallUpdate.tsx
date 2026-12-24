import { useState } from 'react';
import { useRuntimeStore } from '../../stores/runtimeStore';
import { useTransportStore } from '../../stores/transportStore';

const KEY = 'hw-key px-3 min-h-[38px] text-[11px]';

/** Installs the newer build that was found, after a second press. Never while recording. */
export function InstallUpdate({ tag, bytes }: { tag: string; bytes: number }) {
  const recording = useTransportStore((s) => s.transport === 'recording');
  const { installingUpdate, installUpdate } = useRuntimeStore();
  const [asking, setAsking] = useState(false);
  if (!asking || recording || installingUpdate) {
    return (
      <button
        type="button"
        disabled={recording || installingUpdate}
        onClick={() => setAsking(true)}
        className={`${KEY} border-status-warn text-status-warn`}
      >
        {installingUpdate ? 'INSTALLING...' : recording ? 'NO UPDATE WHILE RECORDING' : 'INSTALL UPDATE'}
      </button>
    );
  }
  return (
    <div role="group" aria-label="Install the update?" className="flex flex-wrap items-center gap-2">
      <span className="text-[11px]">
        Download {tag} ({Math.max(1, Math.round(bytes / 1e6))} MB) and install it? The app closes and opens again.
        Takes and settings stay.
      </span>
      <button
        type="button"
        onClick={() => {
          setAsking(false);
          void installUpdate();
        }}
        className={`${KEY} border-status-warn text-status-warn`}
      >
        YES, INSTALL
      </button>
      <button type="button" onClick={() => setAsking(false)} className={KEY}>
        NOT NOW
      </button>
    </div>
  );
}
