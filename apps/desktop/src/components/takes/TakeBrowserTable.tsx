import { useState } from 'react';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useSlateStore } from '../../stores/slateStore';
import { useTakeSelection } from '../../stores/takeSelectionStore';
import { useTakesStore } from '../../stores/takesStore';
import { TakePlaybackBar } from './TakePlaybackBar';
import { TakeRow } from './TakeRow';
import { TakeSelectBar } from './TakeSelectBar';
import { TranscriptSearchResults } from './TranscriptSearchResults';

type TakeFilterChip = 'all' | 'circled' | 'this_scene' | 'todays_roll';

const FILTER_CHIPS: Array<{ id: TakeFilterChip; label: string }> = [
  { id: 'all', label: 'ALL' },
  { id: 'circled', label: '★ CIRCLED' },
  { id: 'this_scene', label: 'THIS SCENE' },
  { id: 'todays_roll', label: "TODAY'S ROLL" },
];

/**
 * Full-width columnar Take Browser (Section 6 + Q88 filter chips + Q55 search scope).
 */
export function TakeBrowserTable() {
  const activeRoll = useSlateStore((s) => s.roll);
  const activeScene = useSlateStore((s) => s.scene);
  const [chip, setChip] = useState<TakeFilterChip>('all');
  const { takes, searchQuery, allRollsScope, setSearchQuery, toggleAllRollsScope } =
    useTakesStore();

  const selecting = useTakeSelection((s) => s.selecting);
  const searchTranscripts = useIntelligenceStore((s) => s.searchTranscripts);
  const transcriptHits = searchTranscripts(searchQuery, activeRoll, allRollsScope);
  const transcriptTakeIds = new Set(transcriptHits.map((h) => h.takeId));

  const q = searchQuery.trim().toLowerCase();
  const filtered = takes.filter((t) => {
    const scopeRoll = chip === 'todays_roll' || !allRollsScope;
    if (scopeRoll && t.roll !== activeRoll) return false;
    if (chip === 'circled' && !t.circled) return false;
    if (chip === 'this_scene' && t.scene.toUpperCase() !== activeScene.toUpperCase()) return false;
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
      <div className="flex flex-wrap items-center justify-between gap-2 px-2 py-1 border-b border-border-hard">
        <div className="flex flex-wrap items-center gap-1.5">
          <span className="font-mono text-[11px] font-bold uppercase text-text-secondary">
            TAKE LOG ({filtered.length}) — {allRollsScope ? 'ALL ROLLS' : `ROLL ${activeRoll}`}
          </span>

          {/* Q88: Quick filter chips */}
          <div className="flex items-center gap-1" role="group" aria-label="Take Filter Chips">
            {FILTER_CHIPS.map((fc) => (
              <button
                key={fc.id}
                type="button"
                onClick={() => setChip(fc.id)}
                className={`hw-key px-1.5 py-0.5 text-[10px] font-mono ${
                  chip === fc.id
                    ? 'border-border-active text-border-active bg-bg-inset'
                    : 'text-text-muted'
                }`}
              >
                {fc.label}
              </button>
            ))}
          </div>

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
          <TakeSelectBar shown={filtered} />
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
              {selecting && <th className="px-1.5 py-1" aria-label="Chosen" />}
              <th className="px-1.5 py-1">SCENE</th>
              <th className="px-1.5 py-1">TAKE</th>
              {allRollsScope && <th className="px-1.5 py-1">ROLL</th>}
              <th className="px-1.5 py-1">TC START</th>
              <th className="px-1.5 py-1">DUR</th>
              <th className="px-1.5 py-1">TRKS</th>
              <th className="px-1.5 py-1">COPIES</th>
              <th className="px-1.5 py-1">FLAGS</th>
              <th className="px-1.5 py-1">NOTES</th>
              <th className="px-1.5 py-1 text-right">PLAY</th>
            </tr>
          </thead>
          <tbody>
            {filtered.map((t) => (
              <TakeRow key={t.id} take={t} showRoll={allRollsScope} shown={filtered} />
            ))}
          </tbody>
        </table>
      </div>

      <TakePlaybackBar />
    </section>
  );
}
