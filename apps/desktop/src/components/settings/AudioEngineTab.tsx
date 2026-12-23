import { CanvasMeter } from '../meters/CanvasMeter';
import { InUseOption } from '../common/InUseOption';
import { useEffect, useState } from 'react';
import { cmdListAudioDevices, cmdSelectAudioDevice, cmdSetAudioFormat, cmdSetMeterBallistics } from '../../ipc/commands';
import { useLayoutStore } from '../../stores/layoutStore';
import type { AudioDeviceList } from '../../ipc/types';
import { useTransportStore } from '../../stores/transportStore';
import { useOutputMatrixStore } from '../../stores/outputMatrixStore';
import { applySnapshot, refreshFromBackend } from '../../ipc/backendSync';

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

  const { meterDecayDbPerSec, meterPeakHoldSecs, showRmsOverlay, setMeterDecay, setMeterPeakHold, toggleShowRmsOverlay } = useLayoutStore();
  const [devices, setDevices] = useState<AudioDeviceList | null>(null);
  const [selectedIn, setSelectedIn] = useState<string>('none');
  const [selectedOut, setSelectedOut] = useState<string>('none');
  const [busy, setBusy] = useState(false);
  const [testingHp, setTestingHp] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  /** Push the format to the recorder; on refusal show why and restore the backend's values. */
  const applyFormat = (sr: number, bd: number, f: string) => {
    setErrorMsg(null);
    void cmdSetAudioFormat(sr, bd, f)
      .then((snap) => {
        if (snap) applySnapshot(snap);
      })
      .catch((err) => {
        setErrorMsg(`Audio format not applied: ${String(err)}`);
        void refreshFromBackend().catch(() => undefined);
      });
  };

  const refreshDevices = async () => {
    setBusy(true);
    setErrorMsg(null);
    try {
      const res = await cmdListAudioDevices();
      if (res) {
        setDevices(res);
        setSelectedIn(res.activeInput || 'none');
        setSelectedOut(res.activeOutput || 'none');
      }
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    void refreshDevices();
  }, []);

  const applyDevices = async (nextIn: string, nextOut: string) => {
    const outChanged = nextOut !== selectedOut;
    setSelectedIn(nextIn);
    setSelectedOut(nextOut);
    setBusy(true);
    setErrorMsg(null);
    try {
      const res = await cmdSelectAudioDevice(nextIn, nextOut);
      if (res) {
        setDevices(res);
      }
    } catch (err) {
      setErrorMsg(String(err));
      // Show what the recorder is actually using after a failed/refused switch.
      void refreshDevices();
    }
    // Picking a monitor output arms the live HW OUT bus mixer (HP / MIX / IFB) on that
    // device; picking none returns it to Safe Boot OFF. Independent of input errors.
    if (outChanged) {
      const outputs = useOutputMatrixStore.getState();
      await (nextOut === 'none'
        ? outputs.setEnabled(false, null)
        : outputs.setEnabled(true, `out:${nextOut}`));
    }
    setBusy(false);
  };

  return (
    <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-3 font-mono text-xs">
      <div className="flex items-center justify-between gap-2">
        <div className="font-bold text-border-active uppercase">
          AUDIO INTERFACE &amp; ENGINE {isRec ? '— LOCKED DURING RECORDING' : ''}
        </div>
        <button
          type="button"
          disabled={isRec || busy}
          onClick={() => void refreshDevices()}
          className="px-2.5 py-1 bg-bg-inset border border-border-hard hover:border-border-active text-text-primary disabled:opacity-50"
        >
          {busy ? 'SCANNING...' : 'REFRESH DEVICES'}
        </button>
      </div>

      <div className="px-2.5 py-1.5 bg-bg-inset border border-border-soft flex items-center justify-between">
        <span className={devices?.liveActive ? 'text-status-ok font-bold' : 'text-status-warn'}>
          {devices?.statusMessage ?? 'Browser Preview Mode (no native OS audio host)'}
        </span>
        {errorMsg && <span className="text-status-rec font-bold">{errorMsg}</span>}
      </div>

      <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
        <label className="flex flex-col gap-1">
          <span className="text-text-muted">INPUT AUDIO INTERFACE (WASAPI / ASIO / COREAUDIO / ALSA)</span>
          <select
            disabled={isRec || busy}
            value={selectedIn}
            onChange={(e) => void applyDevices(e.target.value, selectedOut)}
            className="bg-bg-inset border border-border-hard px-2 py-2 text-text-primary"
          >
            <option value="none">-- Select Audio Input Interface --</option>
            <InUseOption id={selectedIn} listed={devices?.inputs ?? []} />
            {(devices?.inputs ?? []).map((dev) => (
              <option key={dev.id} value={dev.id}>
                {dev.name} ({dev.channels}ch · {dev.sampleRate} Hz · {dev.backend})
                {dev.isDefault ? ' [Default]' : ''}
              </option>
            ))}
          </select>
        </label>

        <label className="flex flex-col gap-1">
          <span className="text-text-muted">HEADPHONE MONITOR OUTPUT</span>
          <select
            disabled={isRec || busy}
            value={selectedOut}
            onChange={(e) => void applyDevices(selectedIn, e.target.value)}
            className="bg-bg-inset border border-border-hard px-2 py-2 text-text-primary"
          >
            <option value="none">-- None (HW OUT OFF · tone uses system default) --</option>
            <InUseOption id={selectedOut} listed={devices?.outputs ?? []} />
            {(devices?.outputs ?? []).map((dev) => (
              <option key={dev.id} value={dev.id}>
                {dev.name} ({dev.channels}ch · {dev.sampleRate} Hz · {dev.backend})
                {dev.isDefault ? ' [Default]' : ''}
              </option>
            ))}
          </select>
        </label>
      </div>

      <div className="flex flex-wrap gap-4 pt-1 border-t border-border-soft">
        <label className="flex flex-col gap-1">
          <span className="text-text-muted">SAMPLE RATE</span>
          <select
            disabled={isRec}
            value={sampleRate}
            onChange={(e) => { const sr = Number(e.target.value); if (setSampleRate(sr)) applyFormat(sr, bitDepth, fps); }}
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
            onChange={(e) => { const bd = Number(e.target.value); if (setBitDepth(bd)) applyFormat(sampleRate, bd, fps); }}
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
            onChange={(e) => { const f = e.target.value; setFps(f); applyFormat(sampleRate, bitDepth, f); }}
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

      <div className="flex flex-wrap items-end gap-4 pt-2 border-t border-border-soft">
        <label className="flex flex-col gap-1">
          <span className="text-text-muted">METER FALL-OFF SPEED</span>
          <select
            value={meterDecayDbPerSec}
            onChange={(e) => {
              const v = Number(e.target.value);
              setMeterDecay(v);
              void cmdSetMeterBallistics(v, meterPeakHoldSecs);
            }}
            className="bg-bg-inset border border-border-hard px-2 py-1.5"
          >
            <option value={80}>Ultra Fast (80 dB/s)</option>
            <option value={54}>Fast DAW (54 dB/s - Default)</option>
            <option value={36}>Medium (36 dB/s)</option>
            <option value={24}>Broadcast PPM (24 dB/s)</option>
            <option value={12}>Slow VU (12 dB/s)</option>
          </select>
        </label>
        <label className="flex flex-col gap-1">
          <span className="text-text-muted">PEAK HOLD</span>
          <select
            value={meterPeakHoldSecs}
            onChange={(e) => {
              const v = Number(e.target.value);
              setMeterPeakHold(v);
              void cmdSetMeterBallistics(meterDecayDbPerSec, v);
            }}
            className="bg-bg-inset border border-border-hard px-2 py-1.5"
          >
            <option value={0}>Off</option>
            <option value={1}>1.0 s</option>
            <option value={1.5}>1.5 s (Default)</option>
            <option value={2}>2.0 s</option>
            <option value={4}>4.0 s</option>
          </select>
        </label>
        <label className="flex items-center gap-2 pb-1.5">
          <input type="checkbox" checked={showRmsOverlay} onChange={toggleShowRmsOverlay} />
          <span>Show Cyan RMS Overlay</span>
        </label>
      </div>


      {/* Q105: Live mini input meter + 1 kHz 1s Headphone Test */}
      <div className="flex flex-wrap items-center justify-between gap-3 pt-2 border-t border-border-soft">
        <div className="flex items-center gap-2 flex-1 min-w-[220px]">
          <span className="text-text-muted text-[10px] shrink-0">LIVE INPUT 1</span>
          <div className="flex-1 max-w-[240px]">
            <CanvasMeter channelIndex={0} orientation="horizontal" armed source="input" />
          </div>
        </div>
        <button
          type="button"
          disabled={testingHp}
          onClick={() => {
            setTestingHp(true);
            try {
              const AudioCtx = window.AudioContext || (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
              if (AudioCtx) {
                const ctx = new AudioCtx();
                const osc = ctx.createOscillator();
                const gain = ctx.createGain();
                osc.frequency.value = 1000;
                gain.gain.value = 0.08;
                osc.connect(gain);
                gain.connect(ctx.destination);
                osc.start();
                osc.stop(ctx.currentTime + 1.0);
                window.setTimeout(() => void ctx.close(), 1100);
              }
            } catch {
              // ignore headless audio context errors
            }
            window.setTimeout(() => setTestingHp(false), 1000);
          }}
          className={`hw-key px-3 py-1.5 text-[11px] font-mono ${
            testingHp ? 'border-status-ok text-status-ok' : 'border-border-active text-border-active'
          }`}
        >
          {testingHp ? 'PLAYING 1 kHz TONE...' : 'TEST HEADPHONES (1 kHz 1s)'}
        </button>
      </div>

      <label className="flex items-center gap-2">
        <input type="checkbox" checked={holdToneOnRec} onChange={toggleHoldToneOnRec} />
        <span>Q49: Hold 1 kHz Tone on REC Start (Head-of-Roll override)</span>
      </label>
    </div>
  );
}
