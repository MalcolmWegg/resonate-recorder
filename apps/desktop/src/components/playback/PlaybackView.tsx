import { usePlaybackKeys } from '../../hooks/usePlaybackKeys';
import { useTakeReviewStore, type PlaybackTab } from '../../stores/takeReviewStore';
import { ShowPlaybackPanel } from './ShowPlaybackPanel';
import { TakeReviewPanel } from './TakeReviewPanel';

const TABS: { id: PlaybackTab; label: string }[] = [
  { id: 'takes', label: 'RECORDED TAKES' },
  { id: 'cues', label: 'SHOW CUES' },
];

/** Screen 3: listen back to takes, or play cues to the set. */
export function PlaybackView() {
  const { tab, setTab } = useTakeReviewStore();
  usePlaybackKeys();
  return (
    <div className="flex flex-col flex-1 min-h-0">
      <div role="tablist" aria-label="Playback" className="flex gap-1 px-2 pt-2 bg-bg-base">
        {TABS.map((t) => (
          <button
            key={t.id}
            type="button"
            role="tab"
            aria-selected={tab === t.id}
            onClick={() => setTab(t.id)}
            className={`hw-key min-h-[38px] px-4 text-xs font-mono ${
              tab === t.id ? 'border-border-active text-border-active' : 'text-text-secondary'
            }`}
          >
            {t.label}
          </button>
        ))}
      </div>
      {tab === 'takes' ? <TakeReviewPanel /> : <ShowPlaybackPanel />}
    </div>
  );
}
