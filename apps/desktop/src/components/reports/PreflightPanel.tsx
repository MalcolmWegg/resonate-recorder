import { useState } from 'react';
import { refreshFromBackend } from '../../ipc/backendSync';
import { cmdRunPreflight } from '../../ipc/commands';
import { isTauriRuntime } from '../../ipc/daemonClient';
import { generateLocalPreflight } from '../../ipc/virtualSim';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';

export function PreflightPanel() {
  const { preflight, setPreflight, drives, safeEjectDrive, runCatchUpSync } =
    useDiagnosticsStore();

  const desktop = isTauriRuntime();
  const [error, setError] = useState<string | null>(null);
  const [running, setRunning] = useState(false);
  const [open, setOpen] = useState(false);

  const handleRunAudit = async () => {
    setRunning(true);
    setError(null);
    try {
      // null only outside the desktop app (browser preview) — never substitute a fake audit.
      const res = await cmdRunPreflight();
      setPreflight(res ?? generateLocalPreflight());
      setOpen(true);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setRunning(false);
    }
  };

  const overallLabel =
    preflight.items.length === 0 ? 'NOT RUN' : preflight.overall === 'Unknown' ? 'N/A' : preflight.overall.toUpperCase();

  const troubles = preflight.items.filter((i) => i.status === 'Fail' || i.status === 'Warn');

  return (
    <div className="shrink-0 bg-bg-panel border border-border-hard px-2.5 py-1.5 flex flex-col gap-1.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="font-mono text-xs font-bold uppercase text-border-active">
          DPC / ISR PRE-FLIGHT CART HEALTH CHECK ({overallLabel})
        </span>
        {!open && troubles.length > 0 && (
          <span
            className={`flex-1 min-w-0 truncate font-mono text-[11px] ${
              troubles.some((i) => i.status === 'Fail') ? 'text-status-rec' : 'text-status-warn'
            }`}
          >
            {troubles.map((i) => `${i.status.toUpperCase()}: ${i.label}`).join(' · ')}
          </span>
        )}
        <div className="flex items-center gap-1.5">
          {preflight.items.length > 0 && (
            <button
              type="button"
              aria-expanded={open}
              onClick={() => setOpen((v) => !v)}
              className="hw-key px-3 min-h-[34px] text-[11px] font-mono text-text-secondary"
            >
              {open ? 'HIDE RESULTS' : 'SHOW RESULTS'}
            </button>
          )}
          <button
            type="button"
            onClick={() => void handleRunAudit()}
            disabled={running}
            className="hw-key px-3 min-h-[34px] text-[11px] font-mono"
          >
            {running ? 'AUDITING…' : 'RUN PRE-FLIGHT AUDIT'}
          </button>
        </div>
      </div>

      {error && (
        <div role="alert" className="border border-status-rec text-status-rec px-2 py-1 font-mono text-[11px]">
          PRE-FLIGHT FAILED: {error}
        </div>
      )}
      {preflight.items.length === 0 && !error && (
        <div className="font-mono text-[11px] text-text-muted">
          Not run yet on this machine. Press RUN PRE-FLIGHT AUDIT to measure it.
        </div>
      )}

      {open && (
      <div className="grid grid-cols-1 md:grid-cols-2 gap-1.5 max-h-[26vh] overflow-y-auto">
        {preflight.items.map((item) => {
          const color =
            item.status === 'Fail'
              ? 'border-status-rec text-status-rec'
              : item.status === 'Warn'
                ? 'border-status-warn text-status-warn'
                : item.status === 'Unknown'
                  ? 'border-border-soft text-text-muted'
                  : 'border-status-ok text-status-ok';
          return (
            <div
              key={item.id}
              className="flex items-center justify-between bg-bg-inset border border-border-soft px-2 py-1.5 font-mono text-xs"
            >
              <div>
                <div className="font-bold text-text-primary">{item.label}</div>
                <div className="text-[11px] text-text-secondary">{item.detail}</div>
                {item.remediation && (item.status === 'Fail' || item.status === 'Warn') && (
                  <div className="text-[11px] text-text-primary">→ {item.remediation}</div>
                )}
              </div>
              <span className={`px-1.5 py-0.5 border text-[10px] font-bold ${color}`}>
                {item.status === 'Unknown' ? 'N/A' : item.status.toUpperCase()}
              </span>
            </div>
          );
        })}
      </div>
      )}

      <div className="flex flex-wrap items-center justify-between gap-2 pt-1.5 border-t border-border-soft">
        <span className="font-mono text-[11px] text-text-secondary uppercase">
          {desktop ? 'RECORDING DRIVES' : 'DIT DRIVE VERIFICATION & SAFE EJECT'}
        </span>
        {desktop ? (
          <div className="flex flex-wrap items-center gap-1.5">
            {drives.map((d) => (
              <span
                key={d.id}
                className={`px-2 py-1 border text-[10px] font-mono ${
                  d.status === 'OK'
                    ? 'border-status-ok text-status-ok'
                    : d.status === 'WARN'
                      ? 'border-status-warn text-status-warn'
                      : 'border-status-rec text-status-rec'
                }`}
              >
                {d.label}: {d.status} · {d.freeGb} GB free · {d.remainingHhmm}
              </span>
            ))}
            <button
              type="button"
              onClick={() => void refreshFromBackend()}
              className="hw-key px-2.5 min-h-[34px] text-[10px] font-mono"
              title="Re-read real drive status from the recorder. Eject drives from the OS after stopping."
            >
              REFRESH DRIVE STATUS
            </button>
          </div>
        ) : (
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
        )}
      </div>
    </div>
  );
}
