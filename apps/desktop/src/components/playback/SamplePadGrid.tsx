import { padHasAudio, registerSamplePadFile, triggerSamplePadAudio } from '../../ipc/playbackAudioEngine';
import { forgetSong, keepSong } from '../../ipc/songFiles';
import { EMPTY_PAD_LABEL, useDiagnosticsStore } from '../../stores/diagnosticsStore';
import { RemoveButton } from './RemoveButton';
import { SongStateText } from './SongStateText';

export function SamplePadGrid() {
  const { samplePads, songStates, setSamplePadActive, loadSamplePadFile, clearSamplePad } = useDiagnosticsStore();

  const trigger = (padId: number, loop: boolean) => {
    if (!padHasAudio(padId)) return;
    const playing = triggerSamplePadAudio(padId, loop, () => setSamplePadActive(padId, false));
    setSamplePadActive(padId, playing);
  };

  const empty = (padId: number, file?: string) => {
    clearSamplePad(padId);
    forgetSong(file);
  };

  const handleDrop = (padId: number, e: React.DragEvent<HTMLButtonElement>) => {
    e.preventDefault();
    const file = e.dataTransfer?.files?.[0];
    if (file && /\.(wav|mp3|flac)$/i.test(file.name)) {
      forgetSong(samplePads.find((p) => p.id === padId)?.file);
      registerSamplePadFile(padId, file);
      loadSamplePadFile(padId, file.name, keepSong(`pad-${padId}`, file));
    }
  };

  return (
    <section aria-label="Sample Pad Grid" className="bg-bg-panel border border-border-hard p-2.5 flex flex-col gap-2">
      <div className="flex items-center justify-between gap-2">
        <span className="font-mono text-[11px] font-bold uppercase text-text-secondary">
          SAMPLE PADS (DROP .WAV / .MP3 / .FLAC)
        </span>
      </div>

      <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
        {samplePads.map((pad) => (
          <div key={pad.id} className="flex items-stretch gap-1 min-w-0">
            <button
              type="button"
              onClick={() => trigger(pad.id, pad.loop)}
              onDragOver={(e) => e.preventDefault()}
              onDrop={(e) => handleDrop(pad.id, e)}
              style={{ borderColor: pad.active ? pad.color : undefined }}
              className={`hw-key min-h-[64px] p-2 flex flex-1 min-w-0 flex-col items-start justify-between text-left ${
                pad.active ? 'bg-bg-inset' : ''
              }`}
            >
              <span className="font-mono text-xs font-bold text-text-primary my-auto break-words min-w-0 max-w-full">
                {pad.label}
              </span>
              <SongStateText state={pad.file ? songStates[pad.file] : undefined} />
            </button>
            {pad.label !== EMPTY_PAD_LABEL && (
              <RemoveButton what={pad.label} onRemove={() => empty(pad.id, pad.file)} />
            )}
          </div>
        ))}
      </div>
    </section>
  );
}
