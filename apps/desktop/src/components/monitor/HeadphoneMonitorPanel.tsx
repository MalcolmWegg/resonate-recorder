import { useMonitorStore } from '../../stores/monitorStore';
import { useOutputMatrixStore } from '../../stores/outputMatrixStore';

/**
 * Ultra-compact independent Headphone Monitor strip (Section 5 & 6: ~15% width,
 * strictly separated from Sound Report exports; Q62 Slate vs hard-blocked PL comms).
 */
export function HeadphoneMonitorPanel() {
  const {
    source,
    soloMode,
    dim,
    privateLineActive,
    mixLimiterEnabled,
    levelPct,
    setSource,
    setSoloMode,
    toggleDim,
    toggleSlate,
    togglePrivateLine,
    toggleMixLimiter,
    setLevelPct,
  } = useMonitorStore();
  const slateActive = useOutputMatrixStore((s) => s.matrix.slateActive);

  return (
    <aside
      aria-label="Headphone Monitor"
      className="w-[210px] flex-shrink-0 bg-bg-panel border-r border-border-hard p-2 flex flex-col gap-1.5"
    >
      <div className="flex items-center justify-between border-b border-border-soft pb-1">
        <span className="font-mono text-[10px] font-bold uppercase text-border-active">
          HP MONITOR
        </span>
        <button
          type="button"
          onClick={() => setSoloMode(soloMode === 'EXCLUSIVE' ? 'ADDITIVE' : 'EXCLUSIVE')}
          className="hw-key px-1.5 py-0.5 text-[9px] font-mono text-text-secondary"
          title="Q11: Exclusive vs Additive Solo"
        >
          {soloMode === 'EXCLUSIVE' ? 'EXCL' : 'ADD'}
        </button>
      </div>

      <div className="grid grid-cols-2 gap-1">
        {(['MIX_LR', 'SOLO', 'PFL', 'PLAYBACK'] as const).map((src) => (
          <button
            key={src}
            type="button"
            onClick={() => setSource(src)}
            className={`hw-key min-h-[28px] text-[10px] font-mono ${
              source === src ? 'border-border-active text-border-active bg-bg-inset' : 'text-text-secondary'
            }`}
          >
            {src.replace('_', ' ')}
          </button>
        ))}
      </div>

      <div className="flex items-center gap-1.5">
        <span className="font-mono text-[10px] text-text-muted">LVL</span>
        <input
          type="range"
          min={0}
          max={100}
          value={levelPct}
          onChange={(e) => setLevelPct(Number(e.target.value))}
          aria-label="Headphone Level"
          className="flex-1 accent-status-accent"
        />
        <span className="font-mono text-[10px] tabular-nums w-7 text-right">{levelPct}%</span>
      </div>

      <div className="grid grid-cols-2 gap-1">
        <button
          type="button"
          onClick={toggleDim}
          className={`hw-key min-h-[30px] text-[10px] font-mono ${
            dim ? 'bg-status-warn text-text-inverse border-status-warn' : ''
          }`}
        >
          DIM -20
        </button>
        <button
          type="button"
          onClick={toggleMixLimiter}
          className={`hw-key min-h-[30px] text-[10px] font-mono ${
            mixLimiterEnabled ? 'border-status-ok text-status-ok' : 'text-text-muted'
          }`}
          title="Q47: -1.0 dBFS true-peak safety limiter on Mix/HP (ISOs raw)"
        >
          LIM -1dB
        </button>
      </div>

      <div className="grid grid-cols-2 gap-1 pt-1 border-t border-border-soft">
        <button
          type="button"
          onClick={toggleSlate}
          className={`hw-key min-h-[36px] text-[10px] font-mono ${
            slateActive ? 'bg-status-accent text-text-inverse border-status-accent' : ''
          }`}
          title="Q62: Voice Slate to Mix L/R + Video Village + HP (ISOs clean)"
        >
          SLATE
        </button>
        <button
          type="button"
          onClick={togglePrivateLine}
          className={`hw-key min-h-[36px] text-[10px] font-mono ${
            privateLineActive ? 'bg-status-info text-text-inverse border-status-info' : ''
          }`}
          title="Q62: Private Line strictly to Boom Op IFB — hard-blocked from Mix/REC"
        >
          PL IFB
        </button>
      </div>
    </aside>
  );
}
