import { useMonitorStore } from '../../stores/monitorStore';

/** Q98: Dedicated bottom headphone output bar inside Patchbay (HP OUT + Mix/Solo/PFL/Dim + Volume). */
export function PatchbayHeadphoneBar() {
  const { outputMode, source, dim, levelPct, setSource, toggleDim, setLevelPct } =
    useMonitorStore();

  const sources: Array<{ id: 'MIX_LR' | 'SOLO' | 'PFL'; label: string }> = [
    { id: 'MIX_LR', label: 'L-R MIX' },
    { id: 'SOLO', label: 'SOLO' },
    { id: 'PFL', label: 'PFL' },
  ];

  return (
    <div
      aria-label="Patchbay Headphone Output Bar"
      className="flex flex-wrap items-center justify-between gap-2 px-2.5 py-1.5 bg-bg-panel border border-border-hard font-mono text-[11px]"
    >
      <div className="flex items-center gap-2">
        <span className="text-border-active font-bold uppercase">HP OUT</span>
        <span className="px-1.5 py-0.5 bg-bg-inset border border-border-soft text-text-secondary text-[10px]">
          {outputMode.replace(/_/g, ' ')}
        </span>
      </div>

      <div className="flex items-center gap-1" role="group" aria-label="Headphone Source">
        {sources.map((s) => (
          <button
            key={s.id}
            type="button"
            onClick={() => setSource(s.id)}
            className={`hw-key px-2 py-1 text-[10px] ${
              source === s.id ? 'border-border-active text-border-active bg-bg-inset' : 'text-text-secondary'
            }`}
          >
            {s.label}
          </button>
        ))}
        <button
          type="button"
          onClick={toggleDim}
          className={`hw-key px-2 py-1 text-[10px] ${
            dim ? 'border-status-warn bg-status-warn text-text-inverse font-bold' : 'text-text-secondary'
          }`}
        >
          DIM -20dB
        </button>
      </div>

      <label className="flex items-center gap-2">
        <span className="text-[10px] text-text-muted">VOL</span>
        <input
          type="range"
          min={0}
          max={100}
          value={levelPct}
          onChange={(e) => setLevelPct(Number(e.target.value))}
          aria-label="Patchbay Headphone Volume"
          className="w-28 accent-border-active"
        />
        <span className="text-[10px] text-text-primary tabular-nums w-8 text-right">
          {levelPct}%
        </span>
      </label>
    </div>
  );
}
