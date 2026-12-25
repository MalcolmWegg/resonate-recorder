import { useState } from 'react';
import { cmdExportReport } from '../../ipc/commands';
import type { ReportExportResult, ReportFormat } from '../../ipc/types';
import { generateLocalReportPreview } from '../../ipc/virtualSim';
import { useEscape } from '../../hooks/useEscape';
import { useLayoutStore } from '../../stores/layoutStore';
import { useSlateStore } from '../../stores/slateStore';
import { useTakesStore } from '../../stores/takesStore';

const FORMATS: ReportFormat[] = ['PDF', 'CSV', 'ALE', 'RPP'];

export function SoundReportModal() {
  const { reportModalOpen, setReportModalOpen } = useLayoutStore();
  const { project, roll: currentRoll } = useSlateStore();
  const takes = useTakesStore((s) => s.takes);
  const [pickedRoll, setPickedRoll] = useState<string | null>(null);
  const roll = pickedRoll ?? currentRoll;
  const [format, setFormat] = useState<ReportFormat>('PDF');
  const [result, setResult] = useState<ReportExportResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  const rollTakes = takes.filter((t) => t.roll === roll);
  const rolls = [...new Set([currentRoll, ...takes.map((t) => t.roll)])];

  /** What was saved before does not belong to what is on the screen now. */
  const fresh = () => {
    setResult(null);
    setError(null);
  };
  const close = () => {
    fresh();
    setPickedRoll(null);
    setReportModalOpen(false);
  };
  useEscape(reportModalOpen, close);

  if (!reportModalOpen) return null;

  const handleGenerate = async () => {
    setError(null);
    try {
      // null only in the browser preview; the desktop app reports real export failures.
      const remote = await cmdExportReport(format, roll);
      setResult(remote ?? generateLocalReportPreview(project, roll, rollTakes, format));
    } catch (err) {
      setResult(null);
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div
      role="dialog"
      aria-label="Sound Report Generator"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4"
    >
      <div className="bg-bg-panel border border-border-hard w-full max-w-[820px] max-h-[88vh] flex flex-col">
        <div className="flex items-center justify-between px-3 py-2 border-b border-border-hard">
          <span className="font-mono text-xs font-bold uppercase text-border-active">
            SOUND REPORT GENERATOR — {project} / ROLL {roll} (US LETTER LANDSCAPE)
          </span>
          <button
            type="button"
            onClick={close}
            className="hw-key min-w-[44px] min-h-[34px] text-xs"
          >
            CLOSE
          </button>
        </div>

        <div className="flex-1 overflow-auto p-3 flex flex-col gap-3">
          <table className="w-full border-collapse font-mono text-xs border border-border-hard">
            <thead className="bg-bg-inset text-text-muted text-[10px] uppercase">
              <tr>
                <th className="border border-border-soft px-2 py-1 text-left">SCENE</th>
                <th className="border border-border-soft px-2 py-1 text-left">TAKE</th>
                <th className="border border-border-soft px-2 py-1 text-left">TC START</th>
                <th className="border border-border-soft px-2 py-1 text-left">DUR</th>
                <th className="border border-border-soft px-2 py-1 text-left">STATUS</th>
                <th className="border border-border-soft px-2 py-1 text-left">NOTES</th>
              </tr>
            </thead>
            <tbody>
              {rollTakes.map((t) => (
                <tr
                  key={t.id}
                  className={t.falseTake ? 'line-through text-text-muted' : 'text-text-primary'}
                >
                  <td className="border border-border-soft px-2 py-1">{t.scene}</td>
                  <td className="border border-border-soft px-2 py-1">
                    T{String(t.take).padStart(2, '0')}
                  </td>
                  <td className="border border-border-soft px-2 py-1">{t.tcStart}</td>
                  <td className="border border-border-soft px-2 py-1">{t.durationTc}</td>
                  <td className="border border-border-soft px-2 py-1">
                    {t.falseTake ? 'FALSE' : t.wildTrack ? 'WILD' : t.circled ? 'CIRCLE' : 'OK'}
                  </td>
                  <td className="border border-border-soft px-2 py-1 font-sans">{t.notes}</td>
                </tr>
              ))}
            </tbody>
          </table>

          {error && (
            <div role="alert" className="bg-bg-inset border border-status-rec p-2 font-mono text-[11px] text-status-rec">
              REPORT NOT SAVED: {error}
            </div>
          )}

          {result && (
            <div className="bg-bg-inset border border-status-ok p-2 font-mono text-[11px]">
              <div className="text-status-ok font-bold mb-1">
                SAVED: {result.filename} ({result.byteLen} bytes)
              </div>
              {result.notSaved && (
                <div role="alert" className="text-status-warn font-bold mb-1">
                  NOT ON EVERY DRIVE: {result.notSaved}
                </div>
              )}
              <pre className="max-h-[140px] overflow-auto text-text-secondary whitespace-pre-wrap">
                {result.preview}
              </pre>
            </div>
          )}
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 border-t border-border-hard bg-bg-inset">
          <div className="flex items-center gap-1.5">
            <select
              value={roll}
              onChange={(e) => {
                fresh();
                setPickedRoll(e.target.value);
              }}
              aria-label="Report Roll"
              className="bg-bg-inset border border-border-hard px-2 min-h-[38px] font-mono text-xs"
            >
              {rolls.map((r) => (
                <option key={r} value={r}>
                  ROLL {r}
                </option>
              ))}
            </select>
            <span className="font-mono text-xs text-text-secondary">FORMAT:</span>
            {FORMATS.map((f) => (
              <button
                key={f}
                type="button"
                onClick={() => setFormat(f)}
                className={`hw-key min-h-[38px] px-3 text-xs font-mono ${
                  format === f ? 'border-border-active text-border-active bg-bg-panel' : ''
                }`}
              >
                {f}
              </button>
            ))}
          </div>
          <button
            type="button"
            onClick={() => void handleGenerate()}
            className="hw-key min-h-[40px] px-5 text-xs font-mono bg-status-accent text-text-inverse border-status-accent"
          >
            GENERATE & SAVE {format}
          </button>
        </div>
      </div>
    </div>
  );
}
