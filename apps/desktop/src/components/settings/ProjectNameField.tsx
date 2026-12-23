import { useState } from 'react';
import { cmdSetProject } from '../../ipc/commands';
import { useSlateStore } from '../../stores/slateStore';
import { useTransportStore } from '../../stores/transportStore';

/** Name of the show, as it goes into every file and report. */
export function ProjectNameField() {
  const project = useSlateStore((s) => s.project);
  const isRec = useTransportStore((s) => s.transport === 'recording');
  const [draft, setDraft] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const save = async () => {
    const name = draft?.trim();
    setDraft(null);
    if (!name || name === project) return;
    try {
      const saved = await cmdSetProject(name);
      useSlateStore.getState().setProject(saved ?? name);
      setError(null);
    } catch (err) {
      setError(String(err));
    }
  };

  return (
    <label className="flex flex-col gap-1">
      <span className="text-text-muted">PROJECT NAME (goes into every file and report)</span>
      <input
        type="text"
        disabled={isRec}
        value={draft ?? project}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => void save()}
        onKeyDown={(e) => {
          if (e.key === 'Enter') e.currentTarget.blur();
        }}
        aria-label="Project Name"
        className="bg-bg-inset border border-border-hard px-2 py-1.5 text-text-primary"
      />
      {error && <span className="text-[11px] text-status-rec font-bold">{error}</span>}
    </label>
  );
}
