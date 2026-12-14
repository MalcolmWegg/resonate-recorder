import { useDiagnosticsStore } from '../../stores/diagnosticsStore';

export function SamplePadGrid() {
  const { samplePads, triggerSamplePad } = useDiagnosticsStore();

  return (
    <section aria-label="Sample Pad Grid" className="bg-bg-panel border border-border-hard p-2.5">
      <div className="font-mono text-[11px] font-bold uppercase text-text-secondary mb-2">
        INSTANT SAMPLE PADS (MULTI-BUS PA / EARWIG)
      </div>
      <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
        {samplePads.map((pad) => (
          <button
            key={pad.id}
            type="button"
            onClick={() => triggerSamplePad(pad.id)}
            style={{ borderColor: pad.active ? pad.color : undefined }}
            className={`hw-key min-h-[68px] p-2 flex flex-col items-start justify-between text-left ${
              pad.active ? 'bg-bg-inset' : ''
            }`}
          >
            <div className="flex items-center justify-between w-full font-mono text-[10px]">
              <span style={{ color: pad.color }}>{pad.hotkey}</span>
              <span className="text-text-muted">{pad.loop ? 'LOOP' : '1-SHOT'}</span>
            </div>
            <span className="font-mono text-xs font-bold text-text-primary">{pad.label}</span>
          </button>
        ))}
      </div>
    </section>
  );
}
