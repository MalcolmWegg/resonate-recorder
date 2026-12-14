import { useTransportStore } from '../../stores/transportStore';

export function AudioEngineTab() {
  const {
    transport,
    sampleRate,
    bitDepth,
    fps,
    holdToneOnRec,
    setSampleRate,
    setBitDepth,
    setFps,
    toggleHoldToneOnRec,
  } = useTransportStore();
  const isRec = transport === 'recording';

  return (
    <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-3 font-mono text-xs">
      <div className="font-bold text-border-active uppercase">
        AUDIO ENGINE {isRec ? '— LOCKED DURING RECORDING' : ''}
      </div>
      <div className="flex flex-wrap gap-4">
        <label className="flex flex-col gap-1">
          <span className="text-text-muted">SAMPLE RATE</span>
          <select
            disabled={isRec}
            value={sampleRate}
            onChange={(e) => setSampleRate(Number(e.target.value))}
            className="bg-bg-inset border border-border-hard px-2 py-1.5"
          >
            {[44100, 48000, 96000, 192000].map((r) => (
              <option key={r} value={r}>
                {r} Hz
              </option>
            ))}
          </select>
        </label>
        <label className="flex flex-col gap-1">
          <span className="text-text-muted">BIT DEPTH</span>
          <select
            disabled={isRec}
            value={bitDepth}
            onChange={(e) => setBitDepth(Number(e.target.value))}
            className="bg-bg-inset border border-border-hard px-2 py-1.5"
          >
            <option value={16}>16-bit PCM</option>
            <option value={24}>24-bit PCM (Default)</option>
            <option value={32}>32-bit Float</option>
          </select>
        </label>
        <label className="flex flex-col gap-1">
          <span className="text-text-muted">TIMECODE FPS</span>
          <select
            disabled={isRec}
            value={fps}
            onChange={(e) => setFps(e.target.value)}
            className="bg-bg-inset border border-border-hard px-2 py-1.5"
          >
            {['23.976', '24', '25', '29.97 DF', '29.97 NDF', '30'].map((f) => (
              <option key={f} value={f}>
                {f} fps
              </option>
            ))}
          </select>
        </label>
      </div>
      <label className="flex items-center gap-2">
        <input type="checkbox" checked={holdToneOnRec} onChange={toggleHoldToneOnRec} />
        <span>Q49: Hold 1 kHz Tone on REC Start (Head-of-Roll override)</span>
      </label>
    </div>
  );
}
