import { useEffect } from 'react';
import { useLiveFollowStore } from '../../stores/liveFollowStore';

/** The one download that auto-follow by words and take transcripts need. */
export function SpeechPackCard() {
  const { pack, installing, message, refreshPack, install, remove } = useLiveFollowStore();
  useEffect(() => {
    void refreshPack();
  }, [refreshPack]);
  return (
    <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2.5 font-mono text-xs">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="font-bold text-border-active uppercase">SPEECH RECOGNITION</span>
        <span className={`px-2 py-0.5 border text-[10px] ${pack?.installed ? 'border-status-green text-status-green' : 'border-border-soft text-text-secondary'}`}>
          {pack?.installed ? 'INSTALLED ✓' : pack?.supported === false ? 'NOT FOR THIS COMPUTER' : 'NOT INSTALLED'}
        </span>
      </div>
      <div className="flex flex-wrap items-center justify-between gap-2 bg-bg-inset border border-border-soft p-2">
        <div className="text-[11px] text-text-secondary min-w-0 flex-1">
          Follows the sides by the words the actors say, and writes the transcripts of your takes. English. One
          download of about 60 MB, after that it works without internet. Nothing you record leaves this computer.
        </div>
        {pack?.installed ? (
          <button type="button" onClick={() => void remove()} className="hw-key px-3 min-h-[38px] text-[11px] border-status-red text-status-red">
            REMOVE
          </button>
        ) : (
          <button
            type="button"
            disabled={installing || !pack?.supported}
            onClick={() => void install()}
            className="hw-key px-3 min-h-[38px] text-[11px] border-border-active text-border-active disabled:opacity-40"
          >
            {installing ? 'DOWNLOADING...' : 'DOWNLOAD AND INSTALL'}
          </button>
        )}
      </div>
      {message && (
        <div role="status" className="px-2.5 py-1.5 bg-bg-inset border border-border-active text-[11px]">
          {message}
        </div>
      )}
    </div>
  );
}
