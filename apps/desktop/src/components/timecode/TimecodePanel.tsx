import { useEffect, useRef, useState } from 'react';
import { getLatestMeterFrame, subscribeMeterFrames } from '../../ipc/meterBus';
import { writeText } from '../../ipc/paint';
import type { TcMode } from '../../ipc/types';
import { useTcStore } from '../../stores/tcStore';
import { useTransportStore } from '../../stores/transportStore';
import { AutoRollRow } from './AutoRollRow';
import { DigitField } from './DigitField';
import { MidiTimecodeRow } from './MidiTimecodeRow';
import { formatTc } from './tcEntry';
import { UserBitsSection } from './UserBitsSection';

const MODES: { id: TcMode; label: string; help: string }[] = [
  {
    id: 'follow_ltc',
    label: 'FOLLOW LTC',
    help: 'Follows the timecode input. If it drops out, TC keeps counting from the last good frame.',
  },
  {
    id: 'jam_once',
    label: 'JAM ONCE',
    help: 'Takes TC from the timecode input once, then free-runs. You can unplug the cable after the jam.',
  },
  { id: 'time_of_day', label: 'TIME OF DAY', help: "Uses this computer's clock." },
  { id: 'free_run', label: 'FREE RUN', help: 'Runs non-stop from the TC you set below.' },
  {
    id: 'rec_run',
    label: 'REC RUN',
    help: 'TC only moves while recording. Always-Record files keep time of day.',
  },
];

function LiveReadout() {
  const ref = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    const apply = (tc: string) => writeText(ref.current, tc);
    apply(getLatestMeterFrame().timecode);
    return subscribeMeterFrames((f) => apply(f.timecode));
  }, []);
  return (
    <div
      ref={ref}
      data-testid="tc-panel-readout"
      className="font-mono text-3xl font-bold tabular-nums text-text-primary"
    />
  );
}

export function TimecodePanel() {
  const { panelOpen, mode, status, userBits, error, setPanelOpen, configure, act } = useTcStore();
  const fps = useTransportStore((s) => s.fps);
  const tcSource = useTransportStore((s) => s.tcSource);
  const rolling = useTransportStore((s) => s.transport === 'recording');
  const [digits, setDigits] = useState('00000000');

  useEffect(() => {
    if (!panelOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setPanelOpen(false);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [panelOpen, setPanelOpen]);

  if (!panelOpen) return null;

  const dropFrame = / DF$/.test(fps);
  const canNudge = mode === 'free_run' || mode === 'rec_run';
  const key = 'hw-key min-h-[44px] px-3 text-xs';

  return (
    <div
      role="dialog"
      aria-label="Timecode"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-3"
    >
      <div className="bg-bg-panel border border-border-hard w-full max-w-[820px] max-h-full overflow-y-auto p-3 flex flex-col gap-3">
        <div className="flex items-center gap-4 border-b border-border-soft pb-2">
          <LiveReadout />
          <div className="flex-1 min-w-0 font-mono text-[11px] text-text-secondary">
            <div className="font-bold">{status || 'TIMECODE'}</div>
            <div className="truncate">
              {fps} fps • {tcSource}
            </div>
            <div data-testid="tc-panel-ub">UB {userBits || '—'}</div>
          </div>
          <button type="button" onClick={() => setPanelOpen(false)} className={key}>
            CLOSE
          </button>
        </div>

        <AutoRollRow />

        {rolling && (
          <div role="status" className="text-xs font-bold text-status-rec">
            Locked while recording.
          </div>
        )}
        {error && (
          <div role="alert" className="text-xs font-bold text-status-warn">
            {error}
          </div>
        )}

        <fieldset disabled={rolling} className="flex flex-col gap-3 disabled:opacity-50">
          <section aria-label="Timecode mode" className="flex flex-col gap-1.5">
            <div className="grid grid-cols-5 gap-1.5">
              {MODES.map((m) => (
                <button
                  key={m.id}
                  type="button"
                  aria-pressed={mode === m.id}
                  onClick={() => void configure({ mode: m.id })}
                  className={`${key} ${mode === m.id ? 'bg-status-accent text-text-inverse border-status-accent' : ''}`}
                >
                  {m.label}
                </button>
              ))}
            </div>
            <div className="flex items-center gap-3 min-h-[44px]">
              <p className="flex-1 text-xs text-text-secondary">
                {MODES.find((m) => m.id === mode)?.help}
              </p>
              {mode === 'jam_once' && (
                <button type="button" onClick={() => void act({ kind: 'jam' })} className={key}>
                  JAM AGAIN
                </button>
              )}
            </div>
          </section>

          <div className="grid grid-cols-1 md:grid-cols-2 gap-4 border-t border-border-soft pt-3">
            <section aria-label="Set timecode" className="flex flex-col gap-2">
              <span className="text-xs font-bold text-text-muted">SET TIMECODE</span>
              <DigitField
                label="Custom timecode"
                value={digits}
                format={(v) => formatTc(v, dropFrame)}
                onChange={setDigits}
                onEnter={() => void act({ kind: 'set', tc: formatTc(digits, dropFrame) })}
              />
              <button
                type="button"
                onClick={() => void act({ kind: 'set', tc: formatTc(digits, dropFrame) })}
                className={`${key} bg-status-accent text-text-inverse border-status-accent`}
              >
                {mode === 'rec_run' ? 'SET' : 'SET AND FREE RUN'}
              </button>
              <div className="grid grid-cols-4 gap-1.5">
                <button type="button" onClick={() => void act({ kind: 'set_to_now' })} className={key}>
                  CLOCK
                </button>
                <button
                  type="button"
                  onClick={() => void act({ kind: 'set', tc: formatTc('0', dropFrame) })}
                  className={key}
                >
                  ZERO
                </button>
                {[-1, 1].map((n) => (
                  <button
                    key={n}
                    type="button"
                    disabled={!canNudge}
                    onClick={() => void act({ kind: 'nudge', frames: n })}
                    className={`${key} disabled:opacity-40`}
                  >
                    {n > 0 ? '+1 FR' : '−1 FR'}
                  </button>
                ))}
              </div>
            </section>
            <UserBitsSection />
          </div>
          <MidiTimecodeRow />
        </fieldset>
      </div>
    </div>
  );
}
