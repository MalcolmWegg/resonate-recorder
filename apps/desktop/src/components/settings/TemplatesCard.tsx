import { useState } from 'react';
import { useTracksStore } from '../../stores/tracksStore';
import { ConfirmDialog } from '../common/ConfirmDialog';

/** Track names that go together. Loading one writes over the names that are there. */
export function TemplatesCard() {
  const { templates, tracks, applyTemplate, saveCurrentAsTemplate } = useTracksStore();
  const [name, setName] = useState('');
  const [loading, setLoading] = useState<string | null>(null);
  const names = templates.find((t) => t.name === loading)?.trackNames ?? [];
  const lost = tracks.filter((t, i) => names[i] && names[i] !== t.name && !t.ltcChannel);

  return (
    <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2.5 font-mono text-xs">
      <div className="font-bold text-border-active uppercase">TRACK NAME TEMPLATES</div>
      <div className="flex gap-2">
        <input
          type="text"
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder="New template name..."
          className="flex-1 px-2 py-1.5 bg-bg-inset border border-border-soft"
        />
        <button
          type="button"
          onClick={() => {
            saveCurrentAsTemplate(name);
            setName('');
          }}
          className="hw-key px-3 min-h-[36px] text-[11px]"
        >
          SAVE CURRENT
        </button>
      </div>
      <div className="flex flex-wrap gap-1.5">
        {templates.map((t) => (
          <button
            key={t.name}
            type="button"
            onClick={() => setLoading(t.name)}
            className="hw-key px-3 py-2 text-[11px]"
          >
            LOAD: {t.name}
          </button>
        ))}
      </div>
      {loading && (
        <ConfirmDialog
          title={`Load ${loading}?`}
          message={
            lost.length === 0
              ? 'The tracks have these names already.'
              : `${lost.length} track names are replaced, among them ${lost
                  .slice(0, 3)
                  .map((t) => t.name)
                  .join(', ')}. SAVE CURRENT keeps them under a name of their own.`
          }
          confirmLabel="LOAD"
          onConfirm={() => {
            applyTemplate(loading);
            setLoading(null);
          }}
          onCancel={() => setLoading(null)}
        />
      )}
    </div>
  );
}
