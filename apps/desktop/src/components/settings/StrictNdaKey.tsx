import { useEffect, useState } from 'react';
import { cmdGetStrictNda, cmdSetStrictNda, type StrictNda } from '../../ipc/strictNda';
import { clearBrowserCopy, flushKept } from '../../stores/kept';
import { useTransportStore } from '../../stores/transportStore';

/** STRICT NDA mode: what tells something about the show is kept on the recording drive only. */
export function StrictNdaKey() {
  const rolling = useTransportStore((s) => s.transport === 'recording');
  const [now, setNow] = useState<StrictNda | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    cmdGetStrictNda().then(setNow, (err) => setError(String(err)));
  }, []);

  const toggle = async () => {
    setBusy(true);
    setError(null);
    try {
      flushKept();
      const next = await cmdSetStrictNda(!now?.on);
      setNow(next);
      if (next?.on) clearBrowserCopy();
    } catch (err) {
      setError(`NOT CHANGED: ${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex flex-col gap-1.5 items-start md:items-end justify-center">
      <button
        type="button"
        onClick={() => void toggle()}
        disabled={!now || busy || rolling}
        aria-pressed={now?.on ?? false}
        title={rolling ? 'Stop the take first' : undefined}
        className={`hw-key px-3 min-h-[40px] text-[11px] ${now?.on ? 'border-status-warn text-status-warn' : ''}`}
      >
        {now?.on ? 'STRICT NDA MODE: ON' : 'STRICT NDA MODE: OFF'}
      </button>
      <span className="text-[10px] text-text-secondary">
        {now?.on
          ? `Track names, patch, cue points, pen marks, name templates, songs and sample pads are kept in ${now.folder}, with a copy on the backup drive if there is one, and not on this computer. Here stay: folders, interface, timecode mode, speech models.`
          : 'Sides and transcripts are always kept with the recordings. ON also moves track names, patch, cue points, pen marks, name templates, songs and sample pads from this computer to the recording drive.'}
      </span>
      {now?.on && now.restartDue && (
        <span className="text-[11px] text-status-warn">
          RESTART THE APP ONCE: the open windows still have traces, the next start removes them.
        </span>
      )}
      {now?.on && now.onThisComputer && (
        <span className="text-[11px] text-status-warn">
          THE RECORDING FOLDER IS ON THIS COMPUTER. Pick one on the drive that leaves with the show.
        </span>
      )}
      {error && (
        <span role="alert" className="text-[11px] text-status-rec">
          {error}
        </span>
      )}
    </div>
  );
}
