import { useEffect, useState } from 'react';
import { cmdGetCompanionInfo, cmdSetCompanionEnabled, cmdSetCompanionViewWithoutPin, type CompanionServerInfo } from '../../ipc/commands';

const errText = (err: unknown) => (err instanceof Error ? err.message : String(err));

export function CompanionControlCard() {
  const [info, setInfo] = useState<CompanionServerInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const loadInfo = () => {
    void cmdGetCompanionInfo()
      .then((res) => {
        if (res) setInfo(res);
      })
      .catch((err: unknown) => setError(errText(err)));
  };

  const apply = async (call: () => Promise<CompanionServerInfo | null>) => {
    setBusy(true);
    setError(null);
    try {
      const res = await call();
      if (res) setInfo(res);
    } catch (err) {
      setError(errText(err));
      loadInfo();
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    loadInfo();
  }, []);

  const running = Boolean(info?.running);
  const viewWithoutPin = Boolean(info?.viewWithoutPin);
  const shownError = error ?? info?.error ?? null;

  return (
    <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2 font-mono text-xs">
      <div className="flex items-center justify-between gap-2">
        <span className="font-bold text-border-active uppercase">
          EXTERNAL CONTROL &amp; LAN COMPANION (RR-CONTROL)
        </span>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            role="switch"
            aria-checked={running}
            aria-label="LAN Companion"
            disabled={busy || info === null}
            onClick={() => void apply(() => cmdSetCompanionEnabled(!running))}
            className={`hw-key px-2 py-0.5 text-[10px] ${running ? 'border-status-ok text-status-ok' : 'text-text-muted'}`}
          >
            {running ? 'ON' : 'OFF'}
          </button>
          <button type="button" onClick={loadInfo} className="hw-key px-2 py-0.5 text-[10px]">
            REFRESH
          </button>
        </div>
      </div>

      <div className="flex items-center justify-between gap-2">
        <span className="text-text-secondary">VIEW SIDES WITHOUT PIN (BOOM OP / SCRIPT SUP)</span>
        <button
          type="button"
          role="switch"
          aria-checked={viewWithoutPin}
          aria-label="View Sides Without PIN"
          disabled={busy || info === null}
          onClick={() => void apply(() => cmdSetCompanionViewWithoutPin(!viewWithoutPin))}
          className={`hw-key px-2 py-0.5 text-[10px] ${viewWithoutPin ? 'border-status-warn text-status-warn' : 'text-text-muted'}`}
        >
          {viewWithoutPin ? 'ON' : 'OFF'}
        </button>
      </div>

      {shownError && (
        <div role="alert" className="border border-status-rec text-status-rec px-2 py-1">
          {shownError}
        </div>
      )}

      {info && info.running ? (
        <div
          data-testid="companion-live-info"
          className="bg-bg-inset border border-status-ok p-2 flex flex-col gap-1"
        >
          <div className="text-status-ok font-bold">● LAN COMPANION SERVER LIVE</div>
          <div>
            URL: <code className="text-text-primary">{info.url}</code> • PIN:{' '}
            <code className="text-border-active font-bold">{info.pin}</code>
          </div>
          <div className="text-[10px] text-text-muted truncate">Pairing URI: {info.qrUri}</div>
          <div className="text-[10px] text-text-muted">
            Anyone on this network with the PIN can control the recorder. Wrong PINs lock out after 5 tries.
          </div>
          {viewWithoutPin && (
            <div data-testid="companion-view-warning" className="text-[10px] text-status-warn">
              Anyone on this network can see the script, timecode and take, and pin cues, without the PIN.
              REC / STOP / slate still need the PIN.
            </div>
          )}
        </div>
      ) : (
        <div className="bg-bg-inset border border-border-soft p-2 text-text-secondary">
          • Stream Deck &amp; iPad LAN Companion is OFF. Turn it ON to serve{' '}
          <code>http://&lt;cart-ip&gt;:8787</code> to devices on this network.
        </div>
      )}

      <div className="text-text-secondary">
        • Privacy (Q28): 100% Zero Telemetry — strictly offline-first
      </div>
    </div>
  );
}
