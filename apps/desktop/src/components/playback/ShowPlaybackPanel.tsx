import { useDiagnosticsStore } from '../../stores/diagnosticsStore';
import { CueMarkerBar } from './CueMarkerBar';
import { SamplePadGrid } from './SamplePadGrid';

/**
 * Screen 3: Show/Cue Playback Engine (simultaneous Play+REC, Multi-Bus PA/Earwig/LTC,
 * Q16 50Hz accented Beat-1 Thumper, BPM + Tap Tempo, Q18 Count-In, Varispeed, Sample Pads).
 */
export function ShowPlaybackPanel() {
  const {
    showCues,
    activeCueId,
    showPlaying,
    showVarispeedPct,
    thumperEnabled,
    thumperHz,
    countInPa,
    countInEarwig,
    abLoopEnabled,
    selectCue,
    toggleShowPlaying,
    panicCutShow,
    setShowVarispeedPct,
    toggleThumper,
    setThumperHz,
    toggleCountInPa,
    toggleCountInEarwig,
    toggleAbLoop,
    tapTempo,
  } = useDiagnosticsStore();

  const activeCue = showCues.find((c) => c.id === activeCueId) ?? showCues[0];

  return (
    <section
      aria-label="Show Playback Engine"
      className="flex flex-col flex-1 min-h-0 overflow-y-auto p-2 gap-2 bg-bg-base"
    >
      <div className="flex flex-wrap items-center justify-between gap-2 p-2 bg-bg-panel border border-border-hard">
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={toggleShowPlaying}
            className={`hw-key min-w-[110px] min-h-[44px] px-3 text-xs font-mono ${
              showPlaying ? 'bg-status-ok text-text-inverse border-status-ok' : ''
            }`}
          >
            {showPlaying ? '■ STOP CUE' : '▶ PLAY CUE'}
          </button>
          <button
            type="button"
            onClick={panicCutShow}
            className="hw-key min-h-[44px] px-3 text-xs font-mono border-status-rec text-status-rec"
          >
            PANIC CUT
          </button>
          <button
            type="button"
            onClick={toggleAbLoop}
            className={`hw-key min-h-[44px] px-3 text-xs font-mono ${
              abLoopEnabled ? 'border-status-warn text-status-warn' : ''
            }`}
          >
            A-B LOOP
          </button>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={toggleThumper}
            className={`hw-key min-h-[44px] px-3 text-xs font-mono ${
              thumperEnabled ? 'border-border-active text-border-active' : 'text-text-muted'
            }`}
            title="Q16: 50 Hz sine burst with accented Beat 1"
          >
            THUMPER {thumperEnabled ? `${thumperHz}Hz` : 'OFF'}
          </button>
          <input
            type="range"
            min={30}
            max={70}
            value={thumperHz}
            onChange={(e) => setThumperHz(Number(e.target.value))}
            aria-label="Thumper Frequency Hz"
            className="w-20 accent-border-active"
          />
          <button
            type="button"
            onClick={tapTempo}
            className="hw-key min-h-[44px] px-3 text-xs font-mono"
          >
            TAP {activeCue.bpm} BPM
          </button>
          <button
            type="button"
            onClick={toggleCountInPa}
            className={`hw-key min-h-[44px] px-2.5 text-[11px] font-mono ${
              countInPa ? 'border-status-ok text-status-ok' : 'text-text-muted'
            }`}
          >
            CI:PA
          </button>
          <button
            type="button"
            onClick={toggleCountInEarwig}
            className={`hw-key min-h-[44px] px-2.5 text-[11px] font-mono ${
              countInEarwig ? 'border-status-ok text-status-ok' : 'text-text-muted'
            }`}
          >
            CI:EARWIG
          </button>
          <div className="flex items-center gap-1.5 bg-bg-inset border border-border-soft px-2 min-h-[44px] font-mono text-xs">
            <span className="text-text-muted">VARI</span>
            <input
              type="range"
              min={50}
              max={150}
              value={showVarispeedPct}
              onChange={(e) => setShowVarispeedPct(Number(e.target.value))}
              aria-label="Varispeed Percent"
              className="w-20 accent-status-accent"
            />
            <span className="tabular-nums w-10 text-right">{showVarispeedPct}%</span>
          </div>
        </div>
      </div>

      <div className="grid grid-cols-1 lg:grid-cols-[280px_1fr] gap-2">
        <div className="bg-bg-panel border border-border-hard p-2 flex flex-col gap-1.5">
          <span className="font-mono text-[11px] font-bold uppercase text-text-secondary">
            SHOW PLAYLIST (SIMULTANEOUS PLAY + REC)
          </span>
          {showCues.map((c) => (
            <button
              key={c.id}
              type="button"
              onClick={() => selectCue(c.id)}
              className={`hw-key p-2 text-left flex flex-col gap-0.5 normal-case ${
                c.id === activeCue.id ? 'border-border-active bg-bg-inset' : ''
              }`}
            >
              <span className="font-mono text-xs font-bold text-text-primary">{c.title}</span>
              <span className="font-mono text-[10px] text-text-secondary">
                {c.bpm} BPM • LTC {c.ltcOffset} • {c.durationSec}s
              </span>
            </button>
          ))}
        </div>

        <CueMarkerBar cue={activeCue} />
      </div>

      <SamplePadGrid />
    </section>
  );
}
