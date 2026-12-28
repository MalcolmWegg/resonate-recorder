import { useEffect, useState } from 'react';
import { invokeBridge } from '../../ipc/daemonClient';
import { pageAgain, pageAgainNow } from '../../ipc/pageAgain';

/** The whole window has failed. Plain on purpose: it uses nothing that may be what is broken. */
export function FaultScreen() {
  const [soon, setSoon] = useState(true);
  const [stopped, setStopped] = useState('');
  useEffect(() => {
    setSoon(pageAgain() - Date.now() < 1000);
  }, []);
  const stop = () =>
    void invokeBridge('stop_record')
      .then(() => setStopped('STOP was given.'))
      .catch(() => setStopped('STOP was refused. Is a take rolling?'));
  return (
    <div
      role="alert"
      className="h-screen w-screen flex flex-col items-center justify-center gap-3 bg-bg-base text-text-primary text-sm p-4 text-center"
    >
      <span className="font-bold text-status-warn">THE WINDOW HAS A FAULT AND STARTS AGAIN BY ITSELF</span>
      <span>The recorder is another part of the app. A take that rolls goes on.</span>
      {!soon && (
        <div className="flex gap-6">
          <button type="button" onClick={pageAgainNow} className="hw-key min-h-[44px] px-4">
            START IT AGAIN NOW
          </button>
          <button type="button" onClick={stop} className="hw-key min-h-[44px] px-4 border-status-rec text-status-rec">
            ■ STOP THE TAKE
          </button>
        </div>
      )}
      {stopped && <span role="status">{stopped}</span>}
    </div>
  );
}
