import { useState } from 'react';
import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';

/**
 * Screen 2: Pro-audio Crosspoint I/O Matrix (Section 6: dense square cells,
 * solid crosspoint dots, row+column hover crosshair highlight, NO diagonal lines).
 */
export function CrosspointMatrix() {
  const { tracks, setInputSource } = useTracksStore();
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const [hoverRow, setHoverRow] = useState<number | null>(null);
  const [hoverCol, setHoverCol] = useState<number | null>(null);

  const resetOneToOne = () => {
    if (isRecording) return;
    tracks.forEach((t, idx) => setInputSource(t.index, idx));
  };

  return (
    <section
      aria-label="Crosspoint I/O Patchbay Matrix"
      className="flex flex-col flex-1 min-h-0 p-2 bg-bg-base gap-2"
    >
      <div className="flex items-center justify-between px-2 py-1.5 bg-bg-panel border border-border-hard">
        <div className="flex items-center gap-3">
          <span className="font-mono text-xs font-bold uppercase text-border-active">
            CROSSPOINT I/O MATRIX — HARDWARE INPUTS (IN 01–{tracks.length}) → RECORDER TRACKS
          </span>
          {isRecording && (
            <span className="font-mono text-[11px] font-bold text-status-rec">
              LOCKED DURING RECORDING
            </span>
          )}
        </div>
        <button
          type="button"
          disabled={isRecording}
          onClick={resetOneToOne}
          className="hw-key px-3 min-h-[34px] text-[11px] font-mono"
        >
          1:1 STRAIGHT PATCH
        </button>
      </div>

      <div className="flex-1 overflow-auto bg-bg-panel border border-border-hard p-2">
        <table className="border-collapse font-mono text-[10px] select-none">
          <thead>
            <tr>
              <th className="sticky left-0 top-0 z-20 bg-bg-inset border border-border-hard px-2 py-1 text-left text-text-muted min-w-[160px]">
                TRACK \ INPUT
              </th>
              {tracks.map((_, inIdx) => (
                <th
                  key={inIdx}
                  className={`sticky top-0 z-10 border border-border-hard w-[32px] h-[32px] text-center tabular-nums ${
                    hoverCol === inIdx
                      ? 'bg-bg-raised text-border-active'
                      : 'bg-bg-inset text-text-secondary'
                  }`}
                >
                  {String(inIdx + 1).padStart(2, '0')}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {tracks.map((track, rowIdx) => (
              <tr key={track.index}>
                <td
                  className={`sticky left-0 z-10 border border-border-hard px-2 py-1 whitespace-nowrap ${
                    hoverRow === rowIdx
                      ? 'bg-bg-raised text-border-active'
                      : 'bg-bg-inset text-text-primary'
                  }`}
                >
                  <span className="text-text-muted mr-1.5">
                    {String(track.number).padStart(2, '0')}
                  </span>
                  {track.name}
                </td>
                {tracks.map((_, colIdx) => {
                  const patched = track.inputSource === colIdx;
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
                      className={`border border-border-soft p-0 text-center ${
                        crosshair ? 'bg-bg-raised' : 'bg-bg-base'
                      }`}
                    >
                      <button
                        type="button"
                        disabled={isRecording}
                        onClick={() => setInputSource(track.index, colIdx)}
                        aria-label={`Route Input ${colIdx + 1} to Track ${track.number}`}
                        className="w-[32px] h-[30px] flex items-center justify-center focus:outline-none focus:ring-1 focus:ring-border-active"
                      >
                        {patched ? (
                          <span
                            className={`inline-block w-3 h-3 ${
                              track.ltcChannel ? 'bg-status-warn' : 'bg-status-ok'
                            }`}
                          />
                        ) : (
                          <span className="inline-block w-1 h-1 bg-border-soft" />
                        )}
                      </button>
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}
