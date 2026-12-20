import { AlwaysRecordRescueBar, buildDemoRescueTake } from './AlwaysRecordRescueBar';
import { useEffect, useState } from 'react';
import {
  cmdGetAlwaysRecordConfig,
  cmdGetAlwaysRecordStatus,
  cmdPickFolder,
  cmdRescueMissedTake,
  cmdRescueMissedTakeByTc,
  cmdSetAlwaysRecordConfig,
  type AlwaysRecordConfig,
  type AlwaysRecordStatus,
  type AlwaysRecordTrackMode,
} from '../../ipc/commands';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';
import { useLayoutStore } from '../../stores/layoutStore';
import { useSlateStore } from '../../stores/slateStore';
import { useTakesStore } from '../../stores/takesStore';
import { useTracksStore } from '../../stores/tracksStore';

const STORAGE_KEY = 'resonate.alwaysrec.v1';
const GB_PRESETS = [10, 25, 50, 100];

function loadSavedConfig(fallbackDir: string): AlwaysRecordConfig {
  const defaults: AlwaysRecordConfig = {
    enabled: false,
    targetDir: fallbackDir,
    maxGb: 25,
    trackMode: 'mix_only',
    customTrackIndices: [0, 1],
  };
  if (typeof window === 'undefined' || !window.localStorage) return defaults;
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    return raw ? { ...defaults, ...(JSON.parse(raw) as Partial<AlwaysRecordConfig>) } : defaults;
  } catch {
    return defaults;
  }
}

/** Per-drive Always-Record ("Black-Box") continuous safety capture & missed-take rescue. */
export function AlwaysRecordCard() {
  const drives = useDiagnosticsStore((s) => s.drives);
  const tracks = useTracksStore((s) => s.tracks);
  const prependTake = useTakesStore((s) => s.prependTake);
  const setStatusMessage = useLayoutStore((s) => s.setStatusMessage);
  const slate = useSlateStore();

  const [cfg, setCfg] = useState<AlwaysRecordConfig>(() =>
    loadSavedConfig(drives[1]?.path ?? drives[0]?.path ?? ''),
  );
  const [status, setStatus] = useState<AlwaysRecordStatus | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);

  useEffect(() => {
    void cmdGetAlwaysRecordConfig()
      .then((res) => { if (res && res.targetDir) setCfg(res); })
      .catch(() => null);
    void cmdGetAlwaysRecordStatus()
      .then((s) => { if (s) setStatus(s); })
      .catch(() => null);
  }, []);

  const applyConfig = async (next: AlwaysRecordConfig) => {
    setCfg(next);
    try {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
    } catch { /* ignore */ }
    const res = await cmdSetAlwaysRecordConfig(next).catch(() => null);
    if (res) {
      setStatus(res);
      setFeedback(res.statusMessage);
      setStatusMessage(`Always-Record: ${res.statusMessage}`);
    } else {
      const msg = next.enabled
        ? `Always-Record ARMED (${next.maxGb} GB cap, ${next.trackMode.replace('_', ' ')}) → ${next.targetDir || 'Select folder'}`
        : 'Always-Record OFF';
      setFeedback(msg);
      setStatusMessage(msg);
    }
  };

  const toggleCustomTrack = (idx: number) => {
    const exists = cfg.customTrackIndices.includes(idx);
    const nextList = exists
      ? cfg.customTrackIndices.filter((i) => i !== idx)
      : [...cfg.customTrackIndices, idx].sort((a, b) => a - b);
    void applyConfig({ ...cfg, trackMode: 'custom', customTrackIndices: nextList.length ? nextList : [0] });
  };

  const handleBrowse = async () => {
    const picked = await cmdPickFolder('Select Always-Record Scratch Drive / Folder').catch(() => null);
    if (picked) {
      void applyConfig({ ...cfg, targetDir: picked });
    } else {
      setFeedback('Native OS folder picker opens in desktop app (or type any drive/folder path).');
    }
  };

  const handleRescue = async (secs: number) => {
    const native = await cmdRescueMissedTake(secs).catch(() => null);
    if (native) {
      prependTake(native);
      setFeedback(`Rescued ${native.filename} into Roll ${native.roll}`);
      setStatusMessage(`Rescued missed take: ${native.filename}`);
      return;
    }
    const demo = buildDemoRescueTake({
      scene: slate.scene, take: slate.take, roll: slate.roll, tcStart: '01:00:00:00', durationSecs: secs,
      trackCount: cfg.trackMode === 'mix_only' ? 2 : cfg.customTrackIndices.length || 2,
      notes: `RESCUED MISSED TAKE (${secs}s Always-Record)`, suffix: 'RESCUE',
    });
    prependTake(demo);
    setFeedback(`Rescued ${demo.filename} (${secs}s) into Take Log`);
    setStatusMessage(`Rescued missed take: ${demo.filename}`);
  };


  const handleRescueTcRange = async (tcIn: string, tcOut: string) => {
    const tcRe = /^\d{2}:\d{2}:\d{2}[:;]\d{2}$/;
    if (!tcRe.test(tcIn) || !tcRe.test(tcOut)) {
      setFeedback('Enter valid TC IN and TC OUT (HH:MM:SS:FF)');
      return;
    }
    try {
      const native = await cmdRescueMissedTakeByTc(tcIn, tcOut);
      if (native) {
        prependTake(native);
        setFeedback(`Rescued ${native.filename} (${tcIn} → ${tcOut})`);
        setStatusMessage(`Rescued TC take: ${native.filename}`);
        return;
      }
    } catch (err) {
      setFeedback(String(err));
      return;
    }
    const demo = buildDemoRescueTake({
      scene: slate.scene, take: slate.take, roll: slate.roll, tcStart: tcIn, durationSecs: 90,
      trackCount: cfg.trackMode === 'mix_only' ? 2 : cfg.customTrackIndices.length || 2,
      notes: `RESCUED TC ${tcIn} → ${tcOut}`, suffix: 'RESCUE_TC',
    });
    prependTake(demo);
    setFeedback(`Rescued ${demo.filename} (${tcIn} → ${tcOut})`);
    setStatusMessage(`Rescued TC take: ${demo.filename}`);
  };

  const usedPct = status
    ? Math.min(100, Math.round((status.usedGb / Math.max(1, status.maxGb)) * 100))
    : 0;

  return (
    <section
      aria-label="Always-Record Safety Tape"
      className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-3 font-mono text-xs"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <div className="font-bold text-border-active uppercase">
            ALWAYS-RECORD SAFETY TAPE (BLACK-BOX CONTINUOUS CAPTURE)
          </div>
          <div className="text-[11px] text-text-muted">
            Continuously records rolling 5-min BWF segments to any drive you choose; auto-prunes at GB cap &amp; pauses &lt; 20 GB free.
          </div>
        </div>
        <button type="button" onClick={() => void applyConfig({ ...cfg, enabled: !cfg.enabled })}
          className={`hw-key px-3 min-h-[34px] text-[11px] font-bold ${
            cfg.enabled
              ? 'bg-status-rec text-white border-status-rec'
              : 'text-text-secondary'
          }`}
        >
          {cfg.enabled ? '● ALWAYS-REC ON' : 'ALWAYS-REC OFF'}
        </button>
      </div>

      {/* 1. Target Drive / Folder */}
      <div className="flex flex-col gap-1.5">
        <div className="flex flex-wrap items-center justify-between gap-1">
          <span className="text-text-muted">TARGET DRIVE / SCRATCH FOLDER</span>
          <div className="flex items-center gap-1">
            {drives.map((d) => (
              <button
                key={d.id}
                type="button"
                onClick={() => void applyConfig({ ...cfg, targetDir: d.path })}
                className={`hw-key px-2 py-0.5 text-[10px] ${
                  cfg.targetDir === d.path ? 'border-border-active text-border-active' : 'text-text-secondary'
                }`}
              >
                USE {d.role}
              </button>
            ))}
          </div>
        </div>
        <div className="flex items-center gap-1.5">
          <input
            type="text"
            value={cfg.targetDir}
            onChange={(e) => setCfg({ ...cfg, targetDir: e.target.value })}
            onBlur={() => void applyConfig(cfg)}
            placeholder="e.g. F:\Scratch or /Volumes/Scratch"
            aria-label="Always-Record Target Folder"
            className="flex-1 bg-bg-inset border border-border-hard px-2 py-1.5 text-text-primary"
          />
          <button type="button" onClick={() => void handleBrowse()}
            className="hw-key px-2.5 py-1.5 text-[11px] shrink-0"
          >
            BROWSE FOLDER
          </button>
        </div>
      </div>

      {/* 2. Rolling Disk Space Cap (GB) */}
      <div className="flex flex-wrap items-center justify-between gap-2 pt-1 border-t border-border-soft">
        <div className="flex flex-wrap items-center gap-1.5">
          <span className="text-text-muted">SPACE CAP (GB):</span>
          {GB_PRESETS.map((gb) => (
            <button
              key={gb}
              type="button"
              onClick={() => void applyConfig({ ...cfg, maxGb: gb })}
              className={`hw-key px-2 py-1 text-[10px] ${
                cfg.maxGb === gb ? 'border-border-active text-border-active' : 'text-text-secondary'
              }`}
            >
              {gb} GB
            </button>
          ))}
          <input
            type="number"
            min={1}
            max={2000}
            value={cfg.maxGb}
            onChange={(e) => void applyConfig({ ...cfg, maxGb: Math.max(1, Number(e.target.value) || 1) })}
            aria-label="Always-Record Space Cap GB"
            className="w-20 bg-bg-inset border border-border-hard px-2 py-1 text-center text-text-primary tabular-nums"
          />
        </div>
        {status && (
          <div className="text-[10px] text-text-secondary tabular-nums">
            USED: {status.usedGb.toFixed(2)} / {status.maxGb.toFixed(0)} GB ({usedPct}% • {status.segmentCount} segs)
          </div>
        )}
      </div>

      {/* 3. Track Selection (Mix Only / All Armed / Custom Tracks) */}
      <div className="flex flex-col gap-1.5 pt-1 border-t border-border-soft">
        <div className="flex flex-wrap items-center gap-1.5" role="group" aria-label="Always-Record Track Scope">
          <span className="text-text-muted">TRACKS TO CAPTURE:</span>
          {(
            [
              ['mix_only', 'MIX L/R ONLY'],
              ['armed_tracks', 'ALL ARMED TRACKS'],
              ['custom', 'CUSTOM TRACKS'],
            ] as Array<[AlwaysRecordTrackMode, string]>
          ).map(([mode, label]) => (
            <button
              key={mode}
              type="button"
              onClick={() => void applyConfig({ ...cfg, trackMode: mode })}
              className={`hw-key px-2.5 py-1 text-[10px] ${
                cfg.trackMode === mode
                  ? 'border-border-active text-border-active bg-bg-inset'
                  : 'text-text-secondary'
              }`}
            >
              {label}
            </button>
          ))}
        </div>

        {cfg.trackMode === 'custom' && (
          <div className="flex flex-wrap gap-1 pt-1" aria-label="Custom Always-Record Tracks">
            {tracks.filter((t) => !t.ltcChannel).map((t) => {
              const selected = cfg.customTrackIndices.includes(t.index);
              return (
                <button
                  key={t.index}
                  type="button"
                  onClick={() => toggleCustomTrack(t.index)}
                  className={`hw-key px-2 py-1 text-[10px] ${
                    selected
                      ? 'border-status-ok text-status-ok bg-bg-inset'
                      : 'text-text-muted'
                  }`}
                >
                  {String(t.number).padStart(2, '0')} {t.name}
                </button>
              );
            })}
          </div>
        )}
      </div>

      <AlwaysRecordRescueBar onRescueDuration={(s) => void handleRescue(s)} onRescueTcRange={(i, o) => void handleRescueTcRange(i, o)} />

      {feedback && <div className="text-[11px] text-status-ok">{feedback}</div>}
    </section>
  );
}
