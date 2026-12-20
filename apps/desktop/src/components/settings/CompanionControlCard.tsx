import { useEffect, useState } from 'react';
import { cmdGetCompanionInfo, type CompanionServerInfo } from '../../ipc/commands';

export function CompanionControlCard() {
  const [info, setInfo] = useState<CompanionServerInfo | null>(null);

  const loadInfo = () => {
    void cmdGetCompanionInfo()
      .then((res) => {
        if (res) setInfo(res);
      })
      .catch(() => null);
  };

  useEffect(() => {
    loadInfo();
  }, []);

  return (
    <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2 font-mono text-xs">
      <div className="flex items-center justify-between gap-2">
        <span className="font-bold text-border-active uppercase">
          EXTERNAL CONTROL &amp; LAN COMPANION (RR-CONTROL)
        </span>
        <button type="button" onClick={loadInfo} className="hw-key px-2 py-0.5 text-[10px]">
          REFRESH
        </button>
      </div>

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
        </div>
      ) : (
        <div className="bg-bg-inset border border-border-soft p-2 text-text-secondary">
          • Stream Deck &amp; iPad LAN Companion: <code>http://&lt;cart-ip&gt;:8787</code> (auto-starts in desktop app)
        </div>
      )}

      <div className="text-text-secondary">
        • Mixing Station OSC/REST Bridge (Q61): Enabled — Fill-Empty Name Sync
      </div>
      <div className="text-text-secondary">
        • USB 3-Pedal Default (Q44): Left = False Take | Center = REC/STOP | Right = PTT Slate
      </div>
      <div className="text-text-secondary">
        • Privacy (Q28): 100% Zero Telemetry — strictly offline-first
      </div>
    </div>
  );
}
