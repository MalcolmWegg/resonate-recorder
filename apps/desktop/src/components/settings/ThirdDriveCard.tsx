import { useState } from 'react';
import { cmdPickFolder } from '../../ipc/commands';
import { useThirdStore } from '../../stores/thirdStore';

const KEY = 'hw-key px-2.5 min-h-[36px] text-[11px] disabled:opacity-40';
const takes = (n: number) => (n === 1 ? '1 take' : `${n} takes`);
const STATE = { OFF: 'OFF', READY: 'READY', BUSY: 'COPYING', AWAY: 'NOT CONNECTED', FULL: 'FULL', FAULT: 'FAULT', '': '' };

/** A full copy of the recording folder on a third drive or a NAS, made after each take. */
export function ThirdDriveCard() {
  const { third, refused, order } = useThirdStore();
  const [typed, setTyped] = useState<string | null>(null);
  const [error, setError] = useState('');
  if (!third) return null;
  const on = third.dir !== '';
  const dir = typed ?? third.dir;
  const color = !on
    ? 'text-text-secondary'
    : third.state === 'READY'
      ? 'text-status-ok'
      : third.state === 'BUSY'
        ? 'text-border-active'
        : 'text-status-rec';

  const use = async (folder: string) => {
    setError('');
    await order({ do: 'use', dir: folder.trim() });
    setTyped(null);
  };
  const browse = async () => {
    try {
      const picked = await cmdPickFolder('Select the folder for the third copy');
      if (picked) await use(picked);
    } catch (e) {
      setError(String(e));
    }
  };
  const answer = refused || error || third.said?.text;

  return (
    <section aria-label="Third drive" className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2 font-mono text-xs">
      <div className="flex flex-wrap items-center gap-x-3">
        <span className="font-bold text-border-active uppercase">THIRD DRIVE (A FULL COPY AFTER EACH TAKE, READ BACK)</span>
        <span className={`font-bold ${color}`}>{STATE[third.state]}</span>
      </div>
      <div className="flex items-center gap-1.5">
        <input
          type="text"
          value={dir}
          onChange={(e) => setTyped(e.target.value)}
          placeholder="A folder on a NAS or another drive. Empty: no third copy"
          aria-label="Third Drive Folder"
          className="flex-1 min-w-0 bg-bg-inset border border-border-hard px-2 py-1.5 text-text-primary"
        />
        <button type="button" onClick={() => void browse()} aria-label="Browse Third Drive Folder" className={`${KEY} shrink-0`}>
          BROWSE FOLDER
        </button>
        <button type="button" disabled={!dir.trim() || dir.trim() === third.dir} onClick={() => void use(dir)} className={`${KEY} shrink-0 border-status-ok text-status-ok font-bold`}>
          USE THIS FOLDER
        </button>
      </div>
      {on && (
        <div className="text-text-secondary break-all">
          {third.at && `${third.at} • ${third.freeGb} of ${third.totalGb} GB free • `}
          {takes(third.onIt)} on it
          {third.waiting > 0 && <span className="text-status-warn"> • {takes(third.waiting)} not yet</span>}
        </div>
      )}
      {on && third.sameDrive && (
        <div className="text-status-warn">This is on the same drive as the recordings. If that drive fails, this copy is lost too.</div>
      )}
      {third.now && <div role="status" className="text-border-active">{third.now}</div>}
      {third.problems.map((p) => (
        <div key={p} className="text-status-warn">{p}</div>
      ))}
      {answer && (
        <div role="alert" className={!refused && !error && third.said?.ok ? 'text-status-ok' : 'text-status-warn'}>{answer}</div>
      )}
      {on && (
        <div className="flex flex-wrap gap-1.5">
          <button type="button" className={KEY} onClick={() => void order({ do: 'again' })} title="Compares everything that is there and copies what is missing">
            CHECK AND COPY NOW
          </button>
          <button type="button" className={KEY} onClick={() => void order({ do: 'eject' })} title="For a drive that can be taken out">
            SAFE EJECT THIRD DRIVE
          </button>
          <button type="button" className={KEY} onClick={() => void order({ do: 'off' })} title="Nothing on the drive is changed">
            STOP USING IT
          </button>
        </div>
      )}
    </section>
  );
}
