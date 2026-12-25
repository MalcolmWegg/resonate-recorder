import { useEffect, useRef, useState } from 'react';
import { subscribeMeterFrames } from '../../ipc/meterBus';
import { useOutputMatrixStore } from '../../stores/outputMatrixStore';
import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';
import { UNPATCHED_INPUT } from '../../ipc/types';
import { ConfirmDialog } from '../common/ConfirmDialog';
import { PatchbayHeadphoneBar } from './PatchbayHeadphoneBar';
import { OutputMatrixPanel } from './OutputMatrixPanel';
import { PatchbayInspectorPanel } from './PatchbayInspectorPanel';

const BANKS = [
  { id: 0, label: '1–16', start: 0, end: 16 },
  { id: 1, label: '17–32', start: 16, end: 32 },
  { id: 2, label: '33–48', start: 32, end: 48 },
  { id: 3, label: '49–64', start: 48, end: 64 },
];

/**
 * Screen 2: Pro-audio Crosspoint I/O Matrix (Q94 live input signal LEDs,
 * Q95 64ch bank pagination, Q96/Q97 clean routing, Q98 dedicated HP OUT bar).
 */
export function CrosspointMatrix() {
  const { tracks, setInputSource } = useTracksStore();
  const talkbackInput = useOutputMatrixStore((s) => s.matrix.talkbackInput);
  const syncMatrix = useOutputMatrixStore((s) => s.sync);
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const [hoverRow, setHoverRow] = useState<number | null>(null);
  const [hoverCol, setHoverCol] = useState<number | null>(null);
  const [mode, setMode] = useState<'inputs' | 'outputs'>('inputs');
  const [bankId, setBankId] = useState(0);
  const [askStraight, setAskStraight] = useState(false);
  const [selectedTrackIdx, setSelectedTrackIdx] = useState(0);
  const ledRefs = useRef<Record<number, HTMLSpanElement | null>>({});

  const bank = BANKS[bankId] ?? BANKS[0];
  const inputCols = Array.from({ length: bank.end - bank.start }, (_, i) => bank.start + i);

  useEffect(() => {
    void syncMatrix().catch(() => undefined);
  }, [syncMatrix]);

  // Q94: Update hardware input activity LEDs at ~6 Hz without React re-renders
  useEffect(() => {
    let last = 0;
    return subscribeMeterFrames((frame) => {
      const now = performance.now();
      if (now - last < 160) return;
      last = now;
      for (const ch of inputCols) {
        const el = ledRefs.current[ch];
        if (!el) continue;
        const db = frame.inputPeaksDbfs?.[ch] ?? -96;
        if (db >= -6) {
          el.style.backgroundColor = 'var(--color-warn)';
        } else if (db >= -42) {
          el.style.backgroundColor = 'var(--color-ok)';
        } else {
          el.style.backgroundColor = '#2A2F38';
        }
      }
    });
  }, [bankId]);

  const resetOneToOne = () => {
    if (isRecording) return;
    // The talkback mic is not for tracks.
    tracks.forEach((t, idx) =>
      setInputSource(t.index, idx === talkbackInput ? UNPATCHED_INPUT : idx),
    );
  };

  return (
    <section
      aria-label="Crosspoint I/O Patchbay Matrix"
      className="flex flex-col flex-1 min-h-0 p-2 bg-bg-base gap-2"
    >
      <div className="flex flex-wrap items-center justify-between gap-2 px-2 py-1.5 bg-bg-panel border border-border-hard">
        <div className="flex flex-wrap items-center gap-2">
          <div className="flex items-center gap-1 pr-2 border-r border-border-hard" role="tablist" aria-label="Patchbay Mode">
            <button
              type="button"
              role="tab"
              aria-selected={mode === 'inputs'}
              onClick={() => setMode('inputs')}
              className={`hw-key px-3 min-h-[30px] text-[11px] font-bold ${mode === 'inputs' ? 'border-border-active text-border-active bg-bg-inset' : 'text-text-secondary'}`}
            >
              INPUTS (64CH)
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={mode === 'outputs'}
              onClick={() => setMode('outputs')}
              className={`hw-key px-3 min-h-[30px] text-[11px] font-bold ${mode === 'outputs' ? 'border-status-accent text-status-accent bg-bg-inset' : 'text-text-secondary'}`}
            >
              OUTPUTS &amp; BUSES (16CH)
            </button>
          </div>
          <span className="font-mono text-xs font-bold uppercase text-border-active">
            {mode === 'inputs' ? `IN ${bank.label} → ${tracks.length} CART TRACKS` : '8 BUSES → PHYSICAL OUT 1–16'}
          </span>
          <div className={mode === 'inputs' ? 'flex items-center gap-1' : 'hidden'} role="tablist" aria-label="64ch Input Banks">
            {BANKS.map((b) => (
              <button
                key={b.id}
                type="button"
                role="tab"
                aria-selected={bankId === b.id}
                onClick={() => setBankId(b.id)}
                className={`hw-key px-2 py-1 text-[10px] font-mono ${
                  bankId === b.id
                    ? 'border-border-active text-border-active bg-bg-inset'
                    : 'text-text-secondary'
                }`}
              >
                {b.label}
              </button>
            ))}
          </div>
          {isRecording && (
            <span className="font-mono text-[11px] font-bold text-status-rec">
              LOCKED DURING RECORDING
            </span>
          )}
        </div>
        {mode === 'inputs' && (
          <button
            type="button"
            disabled={isRecording}
            onClick={() => setAskStraight(true)}
            className="hw-key px-3 min-h-[32px] text-[11px] font-mono"
          >
            1:1 STRAIGHT PATCH
          </button>
        )}
        {askStraight && (
          <ConfirmDialog
            title="Replace the input patch"
            message="Input 1 goes to track 1, input 2 to track 2 and so on. The patch you have now is lost."
            confirmLabel="PATCH 1:1"
            onCancel={() => setAskStraight(false)}
            onConfirm={() => {
              setAskStraight(false);
              resetOneToOne();
            }}
          />
        )}
      </div>

      {mode === 'outputs' ? (
        <OutputMatrixPanel />
      ) : (
      <div className="grid grid-cols-1 xl:grid-cols-[auto_1fr] gap-2 flex-1 min-h-0">
      <div className="overflow-auto bg-bg-panel border border-border-hard p-2">
        <table className="border-collapse font-mono text-[10px] select-none">
          <thead>
            <tr>
              <th className="sticky left-0 top-0 z-20 bg-bg-inset border border-border-hard px-2 py-1 text-left text-text-muted min-w-[164px]">
                TRACK \ HW INPUT
              </th>
              {inputCols.map((inIdx) => (
                <th
                  key={inIdx}
                  className={`sticky top-0 z-10 border border-border-hard w-[38px] py-1 text-center tabular-nums ${
                    hoverCol === inIdx
                      ? 'bg-border-active/25 text-border-active font-bold'
                      : 'bg-bg-inset text-text-secondary'
                  }`}
                >
                  <div className="flex flex-col items-center gap-0.5">
                    <span
                      ref={(node) => {
                        ledRefs.current[inIdx] = node;
                      }}
                      data-testid={`hw-input-led-${inIdx + 1}`}
                      className="inline-block w-2 h-2 rounded-full"
                      style={{ backgroundColor: '#2A2F38' }}
                      title={`Q94: Live signal activity LED for HW Input ${inIdx + 1}`}
                    />
                    <span>{String(inIdx + 1).padStart(2, '0')}</span>
                    {inIdx === talkbackInput && (
                      <span className="text-status-info font-bold" title="Talkback mic: never recorded">
                        TB
                      </span>
                    )}
                  </div>
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {tracks.map((track, rowIdx) => (
              <tr key={track.index}>
                <td
                  onClick={() => setSelectedTrackIdx(track.index)}
                  className={`sticky left-0 z-10 border border-border-hard px-2 py-1 whitespace-nowrap cursor-pointer ${
                    hoverRow === rowIdx
                      ? 'bg-border-active/25 text-border-active font-bold'
                      : 'bg-bg-inset text-text-primary'
                  }`}
                >
                  <span className="text-text-muted mr-1.5">
                    {String(track.number).padStart(2, '0')}
                  </span>
                  {track.name}
                </td>
                {inputCols.map((colIdx) => {
                  const patched = track.inputSource === colIdx;
                  const isTarget = hoverRow === rowIdx && hoverCol === colIdx;
                  const crosshair = hoverRow === rowIdx || hoverCol === colIdx;
                  return (
                    <td
                      key={colIdx}
                      onMouseEnter={() => {
                        setHoverRow(rowIdx);
                        setHoverCol(colIdx);
                      }}
                      onMouseLeave={() => {
                        setHoverRow(null);
                        setHoverCol(null);
                      }}
                      className="border border-border-soft p-0 text-center"
                    >
                      <button
                        type="button"
                        disabled={isRecording || (colIdx === talkbackInput && !track.slate)}
                        aria-label={`Route Input ${colIdx + 1} to Track ${track.number}`}
                        aria-pressed={patched}
                        title={
                          colIdx === talkbackInput
                            ? track.slate
                              ? `Track ${track.number} records SLATE from the talkback mic. Click to stop that`
                              : `IN ${colIdx + 1} is the talkback mic. Only the slate track can have it (Outputs)`
                            : patched
                              ? `Click to unpatch IN ${colIdx + 1} from Track ${track.number}`
                              : undefined
                        }
                        onClick={() => setInputSource(track.index, patched ? UNPATCHED_INPUT : colIdx)}
                        className={`w-[38px] h-[30px] flex items-center justify-center text-[11px] font-bold focus:outline-none cursor-pointer ${
                          patched
                            ? 'bg-border-active text-text-inverse'
                            : isTarget
                              ? 'bg-border-active/30 ring-2 ring-inset ring-border-active text-border-active'
                              : crosshair
                                ? 'bg-border-active/12 text-transparent'
                                : 'bg-bg-base text-transparent'
                        }`}
                      >
                        {patched ? '●' : isTarget ? '+' : ''}
                      </button>
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <PatchbayInspectorPanel bankLabel={bank.label} inputCols={inputCols} selectedTrackIdx={selectedTrackIdx} />
      </div>

      )}
      <PatchbayHeadphoneBar />
    </section>
  );
}
