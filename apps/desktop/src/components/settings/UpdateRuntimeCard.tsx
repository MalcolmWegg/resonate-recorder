import { useEffect, useState } from 'react';
import { cmdOpenReleasePage } from '../../ipc/commands';
import { useRuntimeStore } from '../../stores/runtimeStore';
import { InstallUpdate } from './InstallUpdate';
import { StrictNdaKey } from './StrictNdaKey';

const MODE_LABELS: Record<string, string> = {
  portable: 'PORTABLE USB (portable.flag)',
  installed: 'INSTALLED (OS APPDATA)',
};

export function UpdateRuntimeCard() {
  const {
    runtimeEnv,
    updateCheckEnabled,
    updateStatus,
    installingUpdate,
    refreshRuntime,
    toggleUpdateCheck,
    runUpdateCheck,
  } = useRuntimeStore();

  const [pageError, setPageError] = useState<string | null>(null);
  const openPage = (url: string) => {
    setPageError(null);
    void cmdOpenReleasePage(url).catch((err) => setPageError(`${String(err)} The page is ${url}`));
  };

  useEffect(() => {
    void refreshRuntime();
  }, [refreshRuntime]);

  const modeLabel = MODE_LABELS[runtimeEnv.mode] ?? runtimeEnv.mode.toUpperCase();
  const hasUpdate = updateStatus.status === 'update_available';

  return (
    <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2.5 font-mono text-xs">
      <div className="flex items-center justify-between gap-2">
        <span className="font-bold text-border-active uppercase">
          RUNTIME MODE, PRIVACY (Q28/Q54) &amp; UPDATES (Q27)
        </span>
        <span className="px-2 py-0.5 border border-border-soft bg-bg-inset text-[10px]">
          {runtimeEnv.build ?? `v${runtimeEnv.version}`} • ZERO TELEMETRY
        </span>
      </div>

      <div className="grid grid-cols-1 md:grid-cols-2 gap-2 bg-bg-inset border border-border-soft p-2.5">
        <div className="flex flex-col gap-1">
          <div className="text-[10px] text-text-secondary">ACTIVE STORAGE MODE</div>
          <div className="font-bold text-text-primary">{modeLabel}</div>
          <div className="text-[11px] text-text-secondary truncate" title={runtimeEnv.dataDir}>
            Data: {runtimeEnv.dataDir}
          </div>
          <div className="text-[11px] text-text-secondary">
            {runtimeEnv.usesAppdata ? 'In your user folder on this computer' : 'Beside the app, nothing in the user folder'}
          </div>
        </div>

        <StrictNdaKey />
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 bg-bg-inset border border-border-soft p-2.5">
        <div className="flex flex-col gap-0.5">
          <div className="flex items-center gap-2">
            <span className="font-bold">UPDATE CHECK (Q27)</span>
            {hasUpdate && (
              <span className="px-2 py-0.5 bg-status-warn text-black font-bold text-[10px]">
                UPDATE AVAILABLE: v{updateStatus.latestVersion}
              </span>
            )}
          </div>
          <div role="status" className="text-[11px] text-text-secondary">{pageError ?? updateStatus.message}</div>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {hasUpdate && updateStatus.tag && updateStatus.installBytes && (
            <InstallUpdate key={updateStatus.tag} tag={updateStatus.tag} bytes={updateStatus.installBytes} />
          )}
          {hasUpdate && updateStatus.releaseUrl && (
            <button
              type="button"
              onClick={() => openPage(updateStatus.releaseUrl ?? '')}
              className="hw-key px-3 min-h-[38px] text-[11px]"
            >
              OPEN DOWNLOAD PAGE
            </button>
          )}
          <button
            type="button"
            onClick={toggleUpdateCheck}
            disabled={installingUpdate}
            aria-pressed={updateCheckEnabled}
            title="Off: this app never asks the release page, and CHECK FOR UPDATE is locked"
            className={`hw-key px-2.5 min-h-[38px] text-[11px] ${
              updateCheckEnabled ? 'border-status-ok text-status-ok' : 'text-text-secondary'
            }`}
          >
            {updateCheckEnabled ? 'INTERNET CHECK: ALLOWED' : 'INTERNET CHECK: OFF'}
          </button>
          <button
            type="button"
            onClick={() => void runUpdateCheck()}
            disabled={!updateCheckEnabled || installingUpdate || updateStatus.status === 'checking'}
            className="hw-key px-3 min-h-[38px] text-[11px]"
          >
            {updateStatus.status === 'checking' ? 'CHECKING...' : 'CHECK FOR UPDATE'}
          </button>
        </div>
      </div>
    </div>
  );
}
