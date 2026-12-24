import { useEffect } from 'react';
import { useRuntimeStore } from '../../stores/runtimeStore';

export function WhisperModelsCard() {
  const {
    runtimeEnv,
    whisperModels,
    busyModelId,
    statusMessage,
    refreshRuntime,
    downloadModel,
    removeModel,
  } = useRuntimeStore();

  useEffect(() => {
    void refreshRuntime();
  }, [refreshRuntime]);

  return (
    <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2.5 font-mono text-xs">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="font-bold text-border-active uppercase">
          WHISPER MODELS (ONLY WITH THE PROGRAM WHISPER-CLI)
        </span>
        <span className="text-[10px] text-text-secondary truncate" title={runtimeEnv.modelsDir}>
          Dir: {runtimeEnv.modelsDir}
        </span>
      </div>

      <div className="text-[11px] text-text-secondary">
        You do not need these. They make take transcripts more exact, but only when the separate program whisper-cli
        is on this computer. Without it, SPEECH RECOGNITION above writes the transcripts and follows the sides.
      </div>

      {statusMessage && (
        <div className="px-2.5 py-1.5 bg-bg-inset border border-border-active text-[11px]">
          {statusMessage}
        </div>
      )}

      <div className="flex flex-col gap-1.5">
        {whisperModels.map((model) => {
          const isBusy = busyModelId === model.id;
          return (
            <div
              key={model.id}
              className="flex flex-wrap items-center justify-between gap-2 bg-bg-inset border border-border-soft p-2"
            >
              <div className="flex flex-col gap-0.5 min-w-0">
                <div className="flex items-center gap-2">
                  <span className="font-bold text-text-primary">{model.displayName}</span>
                  <span className="px-1.5 py-0.5 border border-border-soft text-[10px] uppercase">
                    {model.language === 'multi' ? 'MULTILINGUAL' : 'ENGLISH'}
                  </span>
                  <span className="text-[10px] text-text-secondary">~{model.approxMb} MB</span>
                  {model.installed && (
                    <span className="px-1.5 py-0.5 bg-status-green/20 border border-status-green text-status-green text-[10px]">
                      INSTALLED ✓
                    </span>
                  )}
                </div>
                <div className="text-[11px] text-text-secondary">{model.description}</div>
              </div>

              <div className="flex items-center gap-1.5">
                {model.installed ? (
                  <button
                    type="button"
                    disabled={busyModelId !== null}
                    onClick={() => void removeModel(model.id)}
                    aria-label={`Remove ${model.id}`}
                    className="hw-key px-3 min-h-[38px] text-[11px] border-status-red text-status-red"
                  >
                    {isBusy ? 'WORKING...' : 'REMOVE'}
                  </button>
                ) : (
                  <button
                    type="button"
                    disabled={busyModelId !== null}
                    onClick={() => void downloadModel(model.id)}
                    aria-label={`Download ${model.id}`}
                    className={`hw-key px-3 min-h-[38px] text-[11px] ${
                      model.recommendedDefault ? 'border-border-active text-border-active' : ''
                    }`}
                  >
                    {isBusy ? 'DOWNLOADING...' : 'DOWNLOAD'}
                  </button>
                )}
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
