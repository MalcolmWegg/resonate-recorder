import { playClickPulse, playThumperPulse } from '../../ipc/playbackAudioEngine';
import { detectedTempo } from '../../ipc/showPlayer';
import { addCueFiles, formatDur } from './cueFiles';
import { useEffect, useRef, useState } from 'react';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';
import { CueMarkerBar } from './CueMarkerBar';
import { SamplePadGrid } from './SamplePadGrid';

/** Screen 3: Show/Cue Playback (real decoded cues, tempo, Thumper/Click, pads, A-B loop). */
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
    abLoopArmed,
    selectCue,
    toggleShowPlaying,
    setShowVarispeedPct,
    toggleThumper,
    setThumperHz,
    toggleCountInPa,
    toggleCountInEarwig,
    stepAbLoop,
    tapTempo,
    setCueBpm,
  } = useDiagnosticsStore();

  const activeCue = showCues.find((c) => c.id === activeCueId) ?? showCues[0];
  const cueBpm = activeCue?.bpm ?? null;
  const [beatPulse, setBeatPulse] = useState(false);
  const [dragActive, setDragActive] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  // Beat LED + Thumper / Click only while a cue with a known tempo is actually rolling.
  useEffect(() => {
    if (!showPlaying || cueBpm === null) {
      setBeatPulse(false);
      return;
    }
    let beatIndex = 0;
    const intervalMs = Math.max(200, Math.round(60000 / Math.max(40, cueBpm)));
    const id = window.setInterval(() => {
      const isBeatOne = beatIndex % 4 === 0;
      beatIndex += 1;
      setBeatPulse(true);
      if (thumperEnabled) playThumperPulse(thumperHz, isBeatOne);
      if (countInEarwig || countInPa) playClickPulse(isBeatOne);
      window.setTimeout(() => setBeatPulse(false), Math.min(120, Math.round(intervalMs * 0.35)));
    }, intervalMs);
    return () => window.clearInterval(id);
  }, [showPlaying, thumperEnabled, thumperHz, countInEarwig, countInPa, cueBpm]);

  const handleAutoBpm = () => {
    if (!activeCue) return;
    const bpm = detectedTempo(activeCue.id);
    if (bpm === null) setMessage('No clear beat detected in this cue — tap or type the BPM.');
    else {
      setCueBpm(bpm);
      setMessage(null);
    }
  };

  const addFiles = async (files: File[]) => setMessage(await addCueFiles(files));

  const handleCueDrop = (e: React.DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    setDragActive(false);
    void addFiles(Array.from(e.dataTransfer?.files ?? []));
  };

  return (
    <section
      aria-label="Show Playback Engine"
      className="flex flex-col flex-1 min-h-0 overflow-y-auto p-2 gap-2 bg-bg-base"
    >
      {/* Top Deck: Transport + Q101 Thumper/BPM/Click + Waveform/Beat Grid/Markers */}
      <div className="flex flex-wrap items-center justify-between gap-2 p-2 bg-bg-panel border border-border-hard">
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={toggleShowPlaying}
            disabled={!activeCue}
            className={`hw-key min-w-[116px] min-h-[42px] px-3 text-xs font-mono ${
              showPlaying ? 'bg-status-ok text-text-inverse border-status-ok' : ''
            }`}
          >
            {showPlaying ? '■ STOP CUE' : '▶ PLAY CUE'}
          </button>
          <button
            type="button"
            onClick={stepAbLoop}
            disabled={!activeCue}
            className={`hw-key min-h-[42px] px-3 text-xs font-mono ${
              abLoopEnabled || abLoopArmed ? 'border-status-warn text-status-warn' : ''
            }`}
            title="Press at the loop start (A), again at the end (B); press once more to clear"
          >
            {abLoopEnabled ? 'A-B LOOP ON' : abLoopArmed ? 'SET B' : 'SET A'}
          </button>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <span
            data-testid="beat-pulse-led"
            aria-label="Beat Pulse LED"
            className={`inline-block w-3 h-3 rounded-full border border-border-hard ${
              beatPulse ? 'bg-status-ok shadow-[0_0_8px_#00C853]' : 'bg-bg-inset'
            }`}
            title="Q101: Visual pulsing beat LED"
          />
          <button
            type="button"
            onClick={tapTempo}
            className="hw-key min-h-[42px] px-3 text-xs font-mono font-bold"
          >
            TAP BPM
          </button>
          <label className="flex items-center gap-1 bg-bg-inset border border-border-soft px-2 min-h-[42px] font-mono text-xs">
            <span className="text-text-muted text-[10px]">BPM</span>
            <input
              type="number"
              min={40}
              max={240}
              value={cueBpm ?? ''}
              disabled={!activeCue}
              placeholder="—"
              onChange={(e) => setCueBpm(Number(e.target.value))}
              aria-label="Direct BPM Input"
              className="w-14 bg-bg-panel border border-border-soft px-1 py-0.5 text-center text-text-primary tabular-nums"
            />
          </label>
          <button
            type="button"
            onClick={handleAutoBpm}
            className="hw-key min-h-[42px] px-2.5 text-[11px] font-mono text-text-secondary"
            title="Q101: Auto-detect cue BPM"
          >
            AUTO-BPM
          </button>
          <button
            type="button"
            onClick={toggleThumper}
            className={`hw-key min-h-[42px] px-3 text-xs font-mono ${
              thumperEnabled ? 'border-border-active text-border-active' : 'text-text-muted'
            }`}
            title="Q16/Q101: 50 Hz sine burst Thumper"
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
            className="w-16 accent-border-active"
          />
          <button
            type="button"
            onClick={toggleCountInEarwig}
            className={`hw-key min-h-[42px] px-2.5 text-[11px] font-mono ${
              countInEarwig ? 'border-status-ok text-status-ok' : 'text-text-muted'
            }`}
          >
            CLICK TO EARWIG
          </button>
          <button
            type="button"
            onClick={toggleCountInPa}
            className={`hw-key min-h-[42px] px-2 text-[10px] font-mono ${
              countInPa ? 'border-status-ok text-status-ok' : 'text-text-muted'
            }`}
          >
            CI:PA
          </button>
          <div className="flex items-center gap-1.5 bg-bg-inset border border-border-soft px-2 min-h-[42px] font-mono text-xs">
            <span className="text-text-muted text-[10px]">VARI</span>
            <input
              type="range"
              min={80}
              max={120}
              value={showVarispeedPct}
              onChange={(e) => setShowVarispeedPct(Number(e.target.value))}
              aria-label="Varispeed Percent"
              className="w-16 accent-status-accent"
            />
            <span className="tabular-nums text-[11px]">{showVarispeedPct}%</span>
          </div>
        </div>
      </div>

      {message && (
        <div role="status" className="bg-bg-panel border border-status-warn px-2 py-1 font-mono text-[11px] text-status-warn">
          {message}
        </div>
      )}

      {activeCue ? (
        <CueMarkerBar cue={activeCue} />
      ) : (
        <div className="bg-bg-panel border border-border-hard p-4 font-mono text-xs text-text-muted text-center">
          NO CUES LOADED — DROP OR BROWSE A .WAV / .MP3 / .FLAC FILE BELOW
        </div>
      )}

      {/* Q99: Bottom Split — Left: Cue Playlist (with Q103 Drag-and-Drop + Browse), Right: Sample Pads + Multi-Bus Outputs */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-2 flex-1 min-h-0">
        <div
          onDragOver={(e) => {
            e.preventDefault();
            setDragActive(true);
          }}
          onDragLeave={() => setDragActive(false)}
          onDrop={handleCueDrop}
          className={`bg-bg-panel border p-2.5 flex flex-col gap-2 ${
            dragActive ? 'border-border-active bg-bg-raised' : 'border-border-hard'
          }`}
        >
          <div className="flex items-center justify-between gap-2">
            <span className="font-mono text-[11px] font-bold uppercase text-text-secondary">
              CUE PLAYLIST (DROP .WAV / .MP3 / .FLAC)
            </span>
            <button
              type="button"
              onClick={() => fileInputRef.current?.click()}
              className="hw-key px-2 py-0.5 text-[10px] font-mono text-border-active"
            >
              + BROWSE AUDIO
            </button>
            <input
              ref={fileInputRef}
              type="file"
              accept=".wav,.mp3,.flac"
              multiple
              aria-label="Browse Playback Audio Files"
              className="hidden"
              onChange={(e) => {
                void addFiles(Array.from(e.target.files ?? []));
                e.target.value = '';
              }}
            />
          </div>

          <div className="flex flex-col gap-1 overflow-y-auto">
            {showCues.map((c) => {
              const active = c.id === activeCue?.id;
              return (
                <button
                  key={c.id}
                  type="button"
                  onClick={() => selectCue(c.id)}
                  className={`flex items-center justify-between px-2.5 py-2 border font-mono text-xs text-left ${
                    active
                      ? 'bg-bg-raised border-border-active text-text-primary'
                      : 'bg-bg-inset border-border-soft text-text-secondary'
                  }`}
                >
                  <span className="font-bold truncate">{c.title}</span>
                  <span className="text-[11px] text-text-muted tabular-nums ml-2 shrink-0">
                    {c.bpm ?? '—'} BPM • {formatDur(c.durationSec)}
                  </span>
                </button>
              );
            })}
          </div>
        </div>

        <div className="flex flex-col gap-2">
          <SamplePadGrid />
          <div className="bg-bg-panel border border-border-hard p-2 flex flex-wrap items-center justify-between gap-2 font-mono text-[10px] text-text-secondary">
            <span className="font-bold text-border-active uppercase">MULTI-BUS OUTPUTS</span>
            <span>BUS 1–2: PA SPEAKERS</span>
            <span>BUS 3: EARWIG IFB</span>
            <span>BUS 4: THUMPER SUB</span>
            <span>BUS 5: LTC OUT</span>
          </div>
        </div>
      </div>
    </section>
  );
}
