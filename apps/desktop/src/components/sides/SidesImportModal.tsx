import { useState } from 'react';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useTransportStore } from '../../stores/transportStore';

const SAMPLE_CALLSHEET = `Type,Scene/Character,Actor
Scene,12A,
Scene,12B,
Cast,ALEX,Jordan Lee
Cast,SARAH,Maya Chen
Cast,MARCUS,Devon Brooks`;

const SAMPLE_SIDES = `42A INT. SOUND STAGE - NIGHT *
ALEX
Keep the generator quiet until we clear the dock. *

SARAH
Copy that, rolling to the catwalk now.`;

/**
 * Import modal for Production Sides (text / `.fdx`) and Call Sheet CSV (`SIDES_INTEGRATION.md`).
 * Never opens while recording (`DESIGN_PHILOSOPHY.md` §3 Quiet-on-Set).
 */
export function SidesImportModal() {
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const {
    sidesImportOpen,
    callSheet,
    setSidesImportOpen,
    importSidesContent,
    importCallSheet,
  } = useIntelligenceStore();

  const [tab, setTab] = useState<'sides' | 'callsheet'>('sides');
  const [title, setTitle] = useState('Imported_Sides.txt');
  const [sidesText, setSidesText] = useState(SAMPLE_SIDES);
  const [csvText, setCsvText] = useState(SAMPLE_CALLSHEET);
  const [status, setStatus] = useState<string | null>(null);

  if (!sidesImportOpen || isRecording) return null;

  const handleImportSides = async () => {
    const fmt = sidesText.trimStart().startsWith('<?xml') ? 'fdx' : 'text';
    await importSidesContent(title.trim() || 'Sides.txt', sidesText, fmt);
    setStatus('Sides imported.');
  };

  const handleImportCallSheet = async () => {
    const res = await importCallSheet(csvText, true);
    setStatus(
      `Imported ${res.shootOrder.length} scenes & ${res.cast.length} cast suggestions (Q42 safe fill).`,
    );
  };

  return (
    <div
      role="dialog"
      aria-label="Import Sides and Call Sheet"
      className="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4"
    >
      <div className="bg-bg-panel border border-border-active max-w-lg w-full p-3 flex flex-col gap-2.5 font-mono text-xs">
        <div className="flex items-center justify-between border-b border-border-hard pb-1.5">
          <span className="font-bold uppercase text-text-primary">
            IMPORT SIDES / CALL SHEET (Q54 NDA PROJECT-ONLY)
          </span>
          <button
            type="button"
            onClick={() => setSidesImportOpen(false)}
            className="hw-key px-2 py-0.5 text-[11px]"
          >
            CLOSE
          </button>
        </div>

        <div className="flex gap-1.5">
          <button
            type="button"
            onClick={() => setTab('sides')}
            className={`hw-key px-2.5 py-1 text-[11px] ${
              tab === 'sides' ? 'border-border-active text-border-active' : 'text-text-secondary'
            }`}
          >
            SIDES / .FDX
          </button>
          <button
            type="button"
            onClick={() => setTab('callsheet')}
            className={`hw-key px-2.5 py-1 text-[11px] ${
              tab === 'callsheet' ? 'border-border-active text-border-active' : 'text-text-secondary'
            }`}
          >
            CALL SHEET CSV
          </button>
        </div>

        {tab === 'sides' ? (
          <>
            <input
              type="text"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              aria-label="Sides Title"
              className="px-2 py-1 bg-bg-inset border border-border-soft text-xs text-text-primary"
            />
            <textarea
              rows={7}
              value={sidesText}
              onChange={(e) => setSidesText(e.target.value)}
              aria-label="Sides Content"
              className="p-2 bg-bg-inset border border-border-soft text-xs text-text-primary font-mono"
            />
            <button
              type="button"
              onClick={() => void handleImportSides()}
              className="hw-key min-h-[44px] border-status-ok text-status-ok font-bold"
            >
              PARSE & LOAD SIDES
            </button>
          </>
        ) : (
          <>
            <textarea
              rows={7}
              value={csvText}
              onChange={(e) => setCsvText(e.target.value)}
              aria-label="Call Sheet CSV"
              className="p-2 bg-bg-inset border border-border-soft text-xs text-text-primary font-mono"
            />
            <button
              type="button"
              onClick={() => void handleImportCallSheet()}
              className="hw-key min-h-[44px] border-status-ok text-status-ok font-bold"
            >
              IMPORT CALL SHEET & SUGGEST LAV TRACKS
            </button>
            {callSheet && (
              <div className="p-2 bg-bg-inset border border-border-soft text-[11px] text-text-secondary">
                <div>SHOOT ORDER: {callSheet.shootOrder.join(' → ') || '—'}</div>
                <div>
                  CAST: {callSheet.suggestions.map((s) => `CH${s.channel} ${s.trackName}`).join(' · ')}
                </div>
              </div>
            )}
          </>
        )}

        {status && <div className="text-[11px] text-status-ok">{status}</div>}
      </div>
    </div>
  );
}
