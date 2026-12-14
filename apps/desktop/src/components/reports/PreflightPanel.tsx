import { cmdRunPreflight } from '../../ipc/commands';
import { generateLocalPreflight } from '../../ipc/virtualSim';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';

export function PreflightPanel() {
  const { preflight, setPreflight, drives, safeEjectDrive, runCatchUpSync } =
    useDiagnosticsStore();

  const handleRunAudit = async () => {
    const res = await cmdRunPreflight();
    setPreflight(res ?? generateLocalPreflight());
  };

  return (
    <div className="bg-bg-panel border border-border-hard p-2.5 flex flex-col gap-2.5">
      <div className="flex items-center justify-between">
        <span className="font-mono text-xs font-bold uppercase text-border-active">
          DPC / ISR PRE-FLIGHT CART HEALTH CHECK ({preflight.overall.toUpperCase()})
        </span>
        <button
          type="button"
          onClick={() => void handleRunAudit()}
          className="hw-key px-3 min-h-[34px] text-[11px] font-mono"
        >
          RUN PRE-FLIGHT AUDIT
        </button>
      </div>

      <div className="grid grid-cols-1 md:grid-cols-2 gap-1.5">
        {preflight.items.map((item) => {
          const color =
            item.status === 'Fail'
              ? 'border-status-rec text-status-rec'
              : item.status === 'Warn'
                ? 'border-status-warn text-status-warn'
                : 'border-status-ok text-status-ok';
          return (
            <div
              key={item.id}
              className="flex items-center justify-between bg-bg-inset border border-border-soft px-2 py-1.5 font-mono text-xs"
            >
              <div>
                <div className="font-bold text-text-primary">{item.label}</div>
                <div className="text-[11px] text-text-secondary">{item.detail}</div>
              </div>
              <span className={`px-1.5 py-0.5 border text-[10px] font-bold ${color}`}>
                {item.status.toUpperCase()}
              </span>
            </div>
          );
        })}
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-border-soft">
        <span className="font-mono text-[11px] text-text-secondary uppercase">
          DIT DRIVE VERIFICATION & SAFE EJECT
        </span>
        <div className="flex flex-wrap gap-1.5">
          {drives.map((d) => (
            <button
              key={d.id}
              type="button"
              onClick={() => safeEjectDrive(d.id)}
              className="hw-key px-2.5 min-h-[34px] text-[10px] font-mono"
            >
              SAFE EJECT {d.label}
            </button>
          ))}
          <button
            type="button"
            onClick={runCatchUpSync}
            className="hw-key px-2.5 min-h-[34px] text-[10px] font-mono border-status-ok text-status-ok"
          >
            CATCH-UP SYNC MIRROR
          </button>
        </div>
      </div>
    </div>
  );
}
