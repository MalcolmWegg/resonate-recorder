import { useEffect, useState } from 'react';
import {
  cmdGetFullState,
  cmdGetStoragePaths,
  cmdSetStoragePaths,
} from '../../ipc/commands';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';
import { useTransportStore } from '../../stores/transportStore';

/**
 * Real disk recording folder configuration (Primary + optional Backup mirror) wired to
 * `get_storage_paths` / `set_storage_paths` in the Rust `DiskRecorder`.
 */
export function StorageTab() {
  const isRec = useTransportStore((s) => s.transport === 'recording');
  const { drives, setDrives } = useDiagnosticsStore();

  const [primaryDir, setPrimaryDir] = useState(drives[0]?.path ?? 'C:\\ResonateRecordings');
  const [backupDir, setBackupDir] = useState(drives[1]?.path ?? '');
  const [busy, setBusy] = useState(false);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const loadPaths = async () => {
    setBusy(true);
    setErrorMsg(null);
    try {
      const res = await cmdGetStoragePaths();
      if (res) {
        setPrimaryDir(res.primaryDir);
        setBackupDir(res.backupDir ?? '');
        setStatusMsg('Loaded active recording paths from engine.');
      }
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    void loadPaths();
  }, []);

  const handleSave = async (nextPrimary: string, nextBackup: string) => {
    if (isRec) return;
    setBusy(true);
    setErrorMsg(null);
    setStatusMsg(null);
    try {
      const cleanedBackup = nextBackup.trim() ? nextBackup.trim() : null;
      const res = await cmdSetStoragePaths(nextPrimary.trim(), cleanedBackup);
      if (res) {
        setPrimaryDir(res.primaryDir);
        setBackupDir(res.backupDir ?? '');
        const full = await cmdGetFullState();
        if (full?.drives) {
          setDrives(full.drives);
        }
        setStatusMsg(`Saved Primary: ${res.primaryDir}${res.backupDir ? ` • Mirror: ${res.backupDir}` : ''}`);
      } else {
        setDrives(
          drives.map((d, idx) =>
            idx === 0 ? { ...d, path: nextPrimary.trim() || d.path } : d,
          ),
        );
        setStatusMsg('Updated recording path (preview mode).');
      }
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setBusy(false);
    }
  };

  const browseFolder = async (target: 'primary' | 'backup') => {
    try {
      const tauriDialog = (window as unknown as {
        __TAURI__?: { dialog?: { open?: (opts: { directory: boolean; title: string }) => Promise<string | null> } };
      }).__TAURI__?.dialog?.open;
      if (tauriDialog) {
        const picked = await tauriDialog({
          directory: true,
          title: target === 'primary' ? 'Select Primary Recording Folder' : 'Select Backup Mirror Folder',
        });
        if (picked) {
          if (target === 'primary') setPrimaryDir(picked);
          else setBackupDir(picked);
          setStatusMsg(`Selected ${target} folder: ${picked}`);
        }
        return;
      }
      setStatusMsg('Native folder picker ready in Windows Tauri desktop build (type path in web preview).');
    } catch (err) {
      setErrorMsg(String(err));
    }
  };

  return (
    <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-3 font-mono text-xs">
      <div className="flex items-center justify-between gap-2">
        <div className="font-bold text-border-active uppercase">
          RECORDING STORAGE FOLDERS (POLY BWF WAV){isRec ? ' — LOCKED DURING RECORDING' : ''}
        </div>
        <button
          type="button"
          disabled={isRec || busy}
          onClick={() => void loadPaths()}
          className="hw-key px-2.5 py-1 text-[11px] disabled:opacity-50"
        >
          REFRESH
        </button>
      </div>

      <div className="grid grid-cols-1 gap-2.5">
        <label className="flex flex-col gap-1">
          <span className="text-text-muted">PRIMARY RECORDING DIRECTORY (e.g. D:\Shoots\NorthStar)</span>
          <div className="flex items-center gap-1.5">
            <input
              type="text"
              disabled={isRec || busy}
              value={primaryDir}
              onChange={(e) => setPrimaryDir(e.target.value)}
              aria-label="Primary Recording Directory"
              className="flex-1 bg-bg-inset border border-border-hard px-2 py-1.5 text-text-primary"
            />
            <button
              type="button"
              disabled={isRec || busy}
              onClick={() => void browseFolder('primary')}
              aria-label="Browse Primary Folder"
              className="hw-key px-2.5 py-1.5 text-[11px] shrink-0"
            >
              BROWSE FOLDER
            </button>
          </div>
        </label>

        <label className="flex flex-col gap-1">
          <span className="text-text-muted">BACKUP MIRROR DIRECTORY (Optional — live dual-write BWF)</span>
          <div className="flex items-center gap-1.5">
            <input
              type="text"
              disabled={isRec || busy}
              value={backupDir}
              onChange={(e) => setBackupDir(e.target.value)}
              placeholder="Leave empty to disable live mirror"
              aria-label="Backup Mirror Directory"
              className="flex-1 bg-bg-inset border border-border-hard px-2 py-1.5 text-text-primary"
            />
            <button
              type="button"
              disabled={isRec || busy}
              onClick={() => void browseFolder('backup')}
              aria-label="Browse Backup Folder"
              className="hw-key px-2.5 py-1.5 text-[11px] shrink-0"
            >
              BROWSE FOLDER
            </button>
          </div>
        </label>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            disabled={isRec || busy || !primaryDir.trim()}
            onClick={() => void handleSave(primaryDir, backupDir)}
            className="hw-key px-3 min-h-[36px] border-status-ok text-status-ok font-bold disabled:opacity-50"
          >
            {busy ? 'SAVING...' : 'SAVE STORAGE PATHS'}
          </button>
          {backupDir && (
            <button
              type="button"
              disabled={isRec || busy}
              onClick={() => {
                setBackupDir('');
                void handleSave(primaryDir, '');
              }}
              className="hw-key px-2.5 min-h-[36px] text-text-secondary disabled:opacity-50"
            >
              CLEAR BACKUP
            </button>
          )}
        </div>
      </div>

      {statusMsg && <div className="text-[11px] text-status-ok">{statusMsg}</div>}
      {errorMsg && <div className="text-[11px] text-status-rec font-bold">{errorMsg}</div>}

      <div className="border-t border-border-soft pt-2 flex flex-col gap-1.5">
        <div className="text-[10px] font-bold text-text-muted uppercase">ACTIVE RECORD TARGETS</div>
        {drives.map((d) => (
          <div key={d.id} className="bg-bg-inset border border-border-soft p-2">
            <div className="font-bold">
              {d.role}: {d.label} — {d.path}
            </div>
            <div className="text-[11px] text-text-secondary">
              GUID: {d.volumeGuid} • Status: {d.status} • Takes Verified: {d.verifiedCount}
            </div>
          </div>
        ))}
      </div>
    </div>
  );
}
