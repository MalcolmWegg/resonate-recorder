import { useEffect, useRef, useState } from 'react';
import { useEscape } from '../../hooks/useEscape';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useTransportStore } from '../../stores/transportStore';

/** Shown as grey hint text only. */
const EXAMPLE_CALLSHEET = `Example:
Shoot Date: 12/22/26
Scene,Set,D/N,Pages
12A,EXT. LOADING DOCK,N,1 2/8
12B,INT. CATWALK,N,6/8
Cast #,Character,Actor,Call
1,ALEX,Jordan Lee,6:00A
2,SARAH,Maya Chen,6:30A
3,MARCUS,Devon Brooks,7:00A`;

const EXAMPLE_SIDES = `Example:
42A INT. SOUND STAGE - NIGHT *
ALEX
Keep the generator quiet until we clear the dock. *

SARAH
Copy that, rolling to the catwalk now.`;

/**
 * Import modal for Production Sides (`.pdf`, `.fdx`, `.fountain`, `.txt`) and Call Sheet CSV.
 * Never opens while recording (`DESIGN_PHILOSOPHY.md` §3 Quiet-on-Set).
 */
export function SidesImportModal() {
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const {
    sidesImportOpen,
    callSheet,
    setSidesImportOpen,
    importSidesContent,
    importSidesPdfFile,
    importCallSheetPdfFile,
    importCallSheet,
  } = useIntelligenceStore();

  const [tab, setTab] = useState<'sides' | 'callsheet'>('sides');
  const [title, setTitle] = useState('');
  const [sidesText, setSidesText] = useState('');
  const [csvText, setCsvText] = useState('');
  const [status, setStatus] = useState<string | null>(null);
  const [dragActive, setDragActive] = useState(false);
  const [busy, setBusy] = useState(false);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  // Every time the window opens: start on the Sides tab with no leftover status line.
  useEffect(() => {
    if (sidesImportOpen) {
      setTab('sides');
      setStatus(null);
    }
  }, [sidesImportOpen]);

  const shown = sidesImportOpen && !isRecording;
  useEscape(shown, () => setSidesImportOpen(false));

  if (!shown) return null;

  const handleSelectedFile = async (file: File | undefined) => {
    if (!file) return;
    setBusy(true);
    setStatus(`Loading ${file.name}...`);
    try {
      const lower = file.name.toLowerCase();
      if (lower.endsWith('.pdf') || file.type === 'application/pdf') {
        const res = await importSidesPdfFile(file);
        setStatus(res.ok ? res.message : `Import error: ${res.message}`);
      } else {
        const text = await file.text();
        setTitle(file.name);
        setSidesText(text);
        const fmt = lower.endsWith('.fdx') || text.trimStart().startsWith('<?xml') ? 'fdx' : lower.endsWith('.fountain') ? 'fountain' : 'text';
        await importSidesContent(file.name, text, fmt);
        setStatus(`Imported ${file.name}.`);
      }
    } catch (err) {
      setStatus(`Import error: ${String(err).replace(/^Error: /, '')}`);
    } finally {
      setBusy(false);
    }
  };

  const handleCallSheetPdf = async (file: File | undefined) => {
    if (!file) return;
    setBusy(true);
    const res = await importCallSheetPdfFile(file).catch((err: unknown) => ({ ok: false, message: String(err) }));
    setStatus(res.ok ? res.message : `Import error: ${res.message}`);
    setBusy(false);
  };

  const handleImportSides = async () => {
    const fmt = sidesText.trimStart().startsWith('<?xml') ? 'fdx' : 'text';
    try {
      await importSidesContent(title.trim() || 'Sides.txt', sidesText, fmt);
      setStatus('Sides imported.');
    } catch (err) {
      setStatus(`Import error: ${String(err).replace(/^Error: /, '')}`);
    }
  };

  const handleImportCallSheet = async () => {
    const res = await importCallSheet(csvText, true);
    setStatus(
      `Imported ${res.shootOrder.length} scenes & ${res.cast.length} cast suggestions (empty fields only).`,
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
            IMPORT SIDES / CALL SHEET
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
            onClick={() => {
              setTab('sides');
              setStatus(null);
            }}
            className={`hw-key px-2.5 py-1 text-[11px] ${
              tab === 'sides' ? 'border-border-active text-border-active' : 'text-text-secondary'
            }`}
          >
            SIDES / .PDF / .FDX
          </button>
          <button
            type="button"
            onClick={() => {
              setTab('callsheet');
              setStatus(null);
            }}
            className={`hw-key px-2.5 py-1 text-[11px] ${
              tab === 'callsheet' ? 'border-border-active text-border-active' : 'text-text-secondary'
            }`}
          >
            CALL SHEET
          </button>
        </div>

        {tab === 'sides' ? (
          <>
            <div
              onDragOver={(e) => {
                e.preventDefault();
                setDragActive(true);
              }}
              onDragLeave={() => setDragActive(false)}
              onDrop={(e) => {
                e.preventDefault();
                setDragActive(false);
                void handleSelectedFile(e.dataTransfer.files?.[0]);
              }}
              className={`border-2 border-dashed p-3 text-center transition-colors ${
                dragActive
                  ? 'border-status-ok bg-bg-raised text-status-ok'
                  : 'border-border-hard bg-bg-inset text-text-secondary'
              }`}
            >
              <input
                ref={fileInputRef}
                type="file"
                accept=".pdf,.fdx,.fountain,.txt"
                aria-label="Choose Sides File"
                onChange={(e) => void handleSelectedFile(e.target.files?.[0])}
                className="hidden"
              />
              <div className="text-[11px] font-bold text-text-primary mb-1.5">
                DROP SIDES FILE HERE (.PDF, .FDX, .FOUNTAIN, .TXT)
              </div>
              <button
                type="button"
                disabled={busy}
                onClick={() => fileInputRef.current?.click()}
                className="hw-key px-3 py-1.5 text-[11px] border-border-active text-border-active font-bold"
              >
                {busy ? 'PARSING FILE...' : 'BROWSE PDF / FDX / TXT FILE'}
              </button>
            </div>

            <input
              type="text"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              aria-label="Sides Title"
              className="px-2 py-1 bg-bg-inset border border-border-soft text-xs text-text-primary"
            />
            <textarea
              rows={5}
              value={sidesText}
              placeholder={EXAMPLE_SIDES}
              onChange={(e) => setSidesText(e.target.value)}
              aria-label="Sides Content"
              className="p-2 bg-bg-inset border border-border-soft text-xs text-text-primary font-mono"
            />
            <button
              type="button"
              disabled={busy || !sidesText.trim()}
              onClick={() => void handleImportSides()}
              className="hw-key min-h-[40px] border-status-ok text-status-ok font-bold"
            >
              PARSE & LOAD SIDES
            </button>
          </>
        ) : (
          <>
            <label className="hw-key flex items-center justify-center min-h-[40px] px-3 text-[11px] border-border-active text-border-active font-bold cursor-pointer">
              {busy ? 'LOADING...' : 'BROWSE CALL SHEET PDF'}
              <input
                type="file"
                accept=".pdf"
                disabled={busy}
                aria-label="Choose Call Sheet File"
                onChange={(e) => void handleCallSheetPdf(e.target.files?.[0])}
                className="hidden"
              />
            </label>
            <div className="text-[10px] text-text-secondary">Opens with the CALL SHEET key. The sides stay loaded. Or paste a CSV to name the tracks:</div>
            <textarea
              rows={7}
              value={csvText}
              placeholder={EXAMPLE_CALLSHEET}
              onChange={(e) => setCsvText(e.target.value)}
              aria-label="Call Sheet CSV"
              className="p-2 bg-bg-inset border border-border-soft text-xs text-text-primary font-mono"
            />
            <button
              type="button"
              onClick={() => void handleImportCallSheet()}
              disabled={!csvText.trim()}
              className="hw-key min-h-[44px] border-status-ok text-status-ok font-bold"
            >
              IMPORT CALL SHEET & FILL EMPTY TRACKS
            </button>
            {callSheet && callSheet.shootOrder.length > 0 && (
              <div className="p-2 bg-bg-inset border border-border-soft text-[11px] text-text-secondary">
                SHOOT ORDER: {callSheet.shootOrder.join(' → ')}
              </div>
            )}
          </>
        )}

        {status && (
          <div
            role="status"
            className={`text-[11px] ${status.startsWith('Import error') ? 'text-status-rec' : 'text-status-ok'}`}
          >
            {status}
          </div>
        )}
      </div>
    </div>
  );
}
