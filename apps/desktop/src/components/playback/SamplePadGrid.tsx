import { padHasAudio, registerSamplePadFile, triggerSamplePadAudio } from '../../ipc/playbackAudioEngine';
import { useState } from 'react';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';

export function SamplePadGrid() {
  const { samplePads, setSamplePadActive, loadSamplePadFile } = useDiagnosticsStore();

  const trigger = (padId: number, loop: boolean) => {
    if (!padHasAudio(padId)) return;
    const playing = triggerSamplePadAudio(padId, loop, () => setSamplePadActive(padId, false));
    setSamplePadActive(padId, playing);
  };
  const [showMeta, setShowMeta] = useState(false);

  const handleDrop = (padId: number, e: React.DragEvent<HTMLButtonElement>) => {
    e.preventDefault();
    const file = e.dataTransfer?.files?.[0];
    if (file && /\.(wav|mp3|flac)$/i.test(file.name)) {
      registerSamplePadFile(padId, file);
      loadSamplePadFile(padId, file.name);
    }
  };

  return (
    <section aria-label="Sample Pad Grid" className="bg-bg-panel border border-border-hard p-2.5 flex flex-col gap-2">
      <div className="flex items-center justify-between gap-2">
        <span className="font-mono text-[11px] font-bold uppercase text-text-secondary">
          SAMPLE PADS (DROP .WAV / .MP3 / .FLAC)
        </span>
        <button
          type="button"
          onClick={() => setShowMeta((v) => !v)}
          aria-expanded={showMeta}
          className={`hw-key px-2 py-0.5 text-[10px] font-mono ${
            showMeta ? 'border-border-active text-border-active' : 'text-text-muted'
          }`}
          title="Q100: Toggle hotkey & 1-shot/loop mode badges"
        >
          {showMeta ? 'HIDE BADGES' : 'PAD OPTIONS'}
        </button>
      </div>

      <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
        {samplePads.map((pad) => (
          <button
            key={pad.id}
            type="button"
            onClick={() => trigger(pad.id, pad.loop)}
            onDragOver={(e) => e.preventDefault()}
            onDrop={(e) => handleDrop(pad.id, e)}
            style={{ borderColor: pad.active ? pad.color : undefined }}
            className={`hw-key min-h-[64px] p-2 flex flex-col items-start justify-between text-left ${
              pad.active ? 'bg-bg-inset' : ''
            }`}
          >
            {showMeta && (
              <div className="flex items-center justify-between w-full font-mono text-[10px]">
                <span style={{ color: pad.color }}>{pad.hotkey}</span>
                <span className="text-text-muted">{pad.loop ? 'LOOP' : '1-SHOT'}</span>
              </div>
            )}
            <span className="font-mono text-xs font-bold text-text-primary my-auto">
              {pad.label}
            </span>
          </button>
        ))}
      </div>
    </section>
  );
}
