import { useState } from 'react';
import type { UiScale } from '../../ipc/types';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';
import { useLayoutStore } from '../../stores/layoutStore';
import { useRuntimeStore } from '../../stores/runtimeStore';
import { useTracksStore } from '../../stores/tracksStore';
import { AudioEngineTab } from './AudioEngineTab';
import { ProfileTransferCard } from './ProfileTransferCard';
import { UpdateRuntimeCard } from './UpdateRuntimeCard';
import { WhisperModelsCard } from './WhisperModelsCard';

type SettingsTab = 'audio' | 'drives' | 'templates' | 'control' | 'appearance' | 'system';

export function SettingsView() {
  const [tab, setTab] = useState<SettingsTab>('audio');
  const [tplName, setTplName] = useState('');
  const drives = useDiagnosticsStore((s) => s.drives);
  const { templates, applyTemplate, saveCurrentAsTemplate } = useTracksStore();
  const { theme, setTheme, uiScale, setUiScale, tcFontSize, setTcFontSize } = useLayoutStore();
  const updateAvailable = useRuntimeStore((s) => s.updateStatus.status === 'update_available');

  return (
    <section
      aria-label="Settings"
      className="grid grid-cols-[200px_1fr] flex-1 min-h-0 bg-bg-base"
    >
      <aside className="bg-bg-panel border-r border-border-hard p-2 flex flex-col gap-1">
        {(
          [
            ['audio', 'AUDIO ENGINE'],
            ['drives', 'DRIVE MIRRORING'],
            ['templates', 'TRACK TEMPLATES'],
            ['control', 'CONTROL & MIXING STN'],
            ['appearance', 'APPEARANCE & PROFILE'],
            ['system', 'SYSTEM & MODELS'],
          ] as Array<[SettingsTab, string]>
        ).map(([id, label]) => (
          <button
            key={id}
            type="button"
            onClick={() => setTab(id)}
            className={`hw-key min-h-[40px] px-2.5 text-left text-[11px] font-mono flex items-center justify-between ${
              tab === id ? 'border-border-active text-border-active bg-bg-inset' : 'text-text-secondary'
            }`}
          >
            <span>{label}</span>
            {id === 'system' && updateAvailable && (
              <span
                aria-label="Update available indicator"
                className="w-2 h-2 rounded-full bg-status-amber"
              />
            )}
          </button>
        ))}
      </aside>

      <div className="p-3 overflow-y-auto flex flex-col gap-3">
        {tab === 'audio' && <AudioEngineTab />}

        {tab === 'drives' && (
          <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2 font-mono text-xs">
            <div className="font-bold text-border-active uppercase">
              VOLUME-GUID DRIVE MIRRORING (Q24)
            </div>
            {drives.map((d) => (
              <div key={d.id} className="bg-bg-inset border border-border-soft p-2">
                <div className="font-bold">
                  {d.role}: {d.label} — {d.path}
                </div>
                <div className="text-[11px] text-text-secondary">
                  GUID: {d.volumeGuid} • {d.freeGb} GB free ({d.remainingHhmm}) • Status: {d.status}
                </div>
              </div>
            ))}
          </div>
        )}

        {tab === 'templates' && (
          <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2.5 font-mono text-xs">
            <div className="font-bold text-border-active uppercase">TRACK NAME TEMPLATES</div>
            <div className="flex gap-2">
              <input
                type="text"
                value={tplName}
                onChange={(e) => setTplName(e.target.value)}
                placeholder="New template name..."
                className="flex-1 px-2 py-1.5 bg-bg-inset border border-border-soft"
              />
              <button
                type="button"
                onClick={() => {
                  saveCurrentAsTemplate(tplName);
                  setTplName('');
                }}
                className="hw-key px-3 min-h-[36px] text-[11px]"
              >
                SAVE CURRENT
              </button>
            </div>
            <div className="flex flex-wrap gap-1.5">
              {templates.map((t) => (
                <button
                  key={t.name}
                  type="button"
                  onClick={() => applyTemplate(t.name)}
                  className="hw-key px-3 py-2 text-[11px]"
                >
                  LOAD: {t.name}
                </button>
              ))}
            </div>
          </div>
        )}

        {tab === 'control' && (
          <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2 font-mono text-xs">
            <div className="font-bold text-border-active uppercase">
              EXTERNAL CONTROL ECOSYSTEM (RR-CONTROL)
            </div>
            <div className="text-text-secondary">
              • Stream Deck HTTP/WS API: <code>127.0.0.1:48080</code> (localhost default)
            </div>
            <div className="text-text-secondary">
              • Mixing Station OSC/REST Bridge (Q61): Enabled — Fill-Empty Name Sync
            </div>
            <div className="text-text-secondary">
              • USB 3-Pedal Default (Q44): Left = False Take | Center = REC/STOP | Right = PTT Slate
            </div>
            <div className="text-text-secondary">
              • Privacy (Q28): 100% Zero Telemetry — strictly offline-first
            </div>
          </div>
        )}

        {tab === 'appearance' && (
          <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-3 font-mono text-xs">
            <div className="font-bold text-border-active uppercase">
              APPEARANCE, SUN MODE (Q30) &amp; UI SCALE (Q57)
            </div>
            <div className="flex flex-wrap gap-3">
              <button
                type="button"
                onClick={() => setTheme('dark')}
                className={`hw-key px-3 min-h-[38px] ${
                  theme === 'dark' ? 'border-border-active text-border-active' : ''
                }`}
              >
                CART DARK
              </button>
              <button
                type="button"
                onClick={() => setTheme('sun')}
                className={`hw-key px-3 min-h-[38px] ${
                  theme === 'sun' ? 'border-border-active text-border-active' : ''
                }`}
              >
                SUN / EXTERIOR MODE
              </button>
              {([85, 100, 115, 130] as UiScale[]).map((sc) => (
                <button
                  key={sc}
                  type="button"
                  onClick={() => setUiScale(sc)}
                  className={`hw-key px-3 min-h-[38px] ${
                    uiScale === sc ? 'border-border-active text-border-active' : ''
                  }`}
                >
                  SCALE {sc}%
                </button>
              ))}
              {([48, 64] as const).map((sz) => (
                <button
                  key={sz}
                  type="button"
                  onClick={() => setTcFontSize(sz)}
                  className={`hw-key px-3 min-h-[38px] ${
                    tcFontSize === sz ? 'border-border-active text-border-active' : ''
                  }`}
                >
                  TC {sz}px
                </button>
              ))}
            </div>
            <ProfileTransferCard />
          </div>
        )}

        {tab === 'system' && (
          <>
            <UpdateRuntimeCard />
            <WhisperModelsCard />
          </>
        )}
      </div>
    </section>
  );
}
