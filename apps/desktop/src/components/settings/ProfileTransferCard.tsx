import { useState } from 'react';
import { exportResonateProfileJson, importResonateProfileJson } from '../../stores/actions';

/** Q59: Portable Cart Brain — 1-click export/import of resonate-profile.json. */
export function ProfileTransferCard() {
  const [jsonText, setJsonText] = useState('');
  const [status, setStatus] = useState('');

  const handleExport = () => {
    setJsonText(exportResonateProfileJson());
    setStatus('Copy the text below and keep it in a file');
  };

  const handleImport = () => {
    const ok = importResonateProfileJson(jsonText);
    setStatus(ok ? 'Profile applied cleanly' : 'NOT APPLIED: this text is no resonate-profile.json');
  };

  return (
    <div className="bg-bg-inset border border-border-soft p-2.5 flex flex-col gap-2">
      <div className="flex items-center justify-between">
        <span className="font-mono text-xs font-bold uppercase text-border-active">
          PORTABLE CART BRAIN (resonate-profile.json)
        </span>
        <div className="flex gap-1.5">
          <button
            type="button"
            onClick={handleExport}
            className="hw-key px-2.5 min-h-[34px] text-[11px] font-mono"
          >
            SHOW JSON
          </button>
          <button
            type="button"
            onClick={handleImport}
            className="hw-key px-2.5 min-h-[34px] text-[11px] font-mono border-status-ok text-status-ok"
          >
            APPLY JSON
          </button>
        </div>
      </div>
      <textarea
        rows={5}
        value={jsonText}
        onChange={(e) => setJsonText(e.target.value)}
        placeholder="SHOW JSON puts this cart's profile here. To load one, paste it and press APPLY JSON."
        className="w-full p-2 bg-bg-base border border-border-soft font-mono text-[11px] text-text-primary focus:border-border-active focus:outline-none"
      />
      {status && <div className="font-mono text-[11px] text-status-ok">{status}</div>}
    </div>
  );
}
