import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useSlateStore } from '../../stores/slateStore';
import { useTakesStore } from '../../stores/takesStore';
import { TakePlaybackBar } from './TakePlaybackBar';
import { TakeRow } from './TakeRow';
import { TranscriptSearchResults } from './TranscriptSearchResults';

/**
 * Full-width columnar Take Browser (Section 6: ROLL hidden by default while viewing active roll,
 * shown when All Rolls toggle is active; Q55 search scope).
 */
export function TakeBrowserTable() {
  const activeRoll = useSlateStore((s) => s.roll);
  const { takes, searchQuery, allRollsScope, setSearchQuery, toggleAllRollsScope } =
    useTakesStore();

  const searchTranscripts = useIntelligenceStore((s) => s.searchTranscripts);
  const transcriptHits = searchTranscripts(searchQuery, activeRoll, allRollsScope);
  const transcriptTakeIds = new Set(transcriptHits.map((h) => h.takeId));

  const q = searchQuery.trim().toLowerCase();
  const filtered = takes.filter((t) => {
    if (!allRollsScope && t.roll !== activeRoll) return false;
    if (!q) return true;
    return (
      t.scene.toLowerCase().includes(q) ||
      String(t.take).includes(q) ||
      t.notes.toLowerCase().includes(q) ||
      t.filename.toLowerCase().includes(q) ||
      transcriptTakeIds.has(t.id)
    );
  });

  return (
    <section aria-label="Take Browser" className="flex flex-col flex-1 min-w-0 bg-bg-panel">
      <div className="flex items-center justify-between gap-2 px-2 py-1 border-b border-border-hard">
        <div className="flex items-center gap-2">
          <span className="font-mono text-[11px] font-bold uppercase text-text-secondary">
            TAKE LOG ({filtered.length}) — {allRollsScope ? 'ALL ROLLS' : `ROLL ${activeRoll}`}
          </span>
          <button
            type="button"
            onClick={toggleAllRollsScope}
            className={`hw-key px-2 py-0.5 text-[10px] font-mono ${
              allRollsScope ? 'border-border-active text-border-active' : 'text-text-secondary'
            }`}
            title="Q55: Toggle Active Roll vs All Rolls (reveals ROLL column)"
          >
            {allRollsScope ? 'ALL ROLLS ON' : 'ALL ROLLS'}
          </button>
        </div>

        <input
          type="text"
          value={searchQuery}
          onChange={(e) => setSearchQuery(e.target.value)}
          placeholder="Search scene, notes, spoken dialogue..."
          aria-label="Search Takes"
          className="w-[220px] px-2 py-0.5 bg-bg-inset border border-border-soft focus:border-border-active focus:outline-none text-xs text-text-primary placeholder:text-text-muted"
        />
      </div>

      <TranscriptSearchResults query={searchQuery} hits={transcriptHits} />

      <div className="flex-1 overflow-y-auto min-h-[120px] max-h-[210px]">
        <table className="w-full border-collapse text-left">
          <thead className="sticky top-0 bg-bg-inset border-b border-border-hard font-mono text-[10px] uppercase text-text-muted">
            <tr>
              <th className="px-1.5 py-1">SCENE</th>
              <th className="px-1.5 py-1">TAKE</th>
              {allRollsScope && <th className="px-1.5 py-1">ROLL</th>}
              <th className="px-1.5 py-1">TC START</th>
              <th className="px-1.5 py-1">DUR</th>
              <th className="px-1.5 py-1">TRKS</th>
              <th className="px-1.5 py-1">FLAGS</th>
              <th className="px-1.5 py-1">NOTES</th>
              <th className="px-1.5 py-1 text-right">PLAY</th>
            </tr>
          </thead>
          <tbody>
            {filtered.map((t) => (
              <TakeRow key={t.id} take={t} showRoll={allRollsScope} />
            ))}
          </tbody>
        </table>
      </div>

      <TakePlaybackBar />
    </section>
  );
}
