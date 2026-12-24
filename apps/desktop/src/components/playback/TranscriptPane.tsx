import { useEffect } from 'react';
import type { TakeEntry } from '../../ipc/types';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useLiveFollowStore } from '../../stores/liveFollowStore';
import { useTakeReviewStore } from '../../stores/takeReviewStore';
import { TranscriptWords } from './TranscriptWords';

interface TranscriptPaneProps {
  take: TakeEntry;
  playheadSec: number;
  playing: boolean;
  disabled: boolean;
  onJump: (sec: number) => void;
}

const KEY = 'hw-key min-h-[38px] px-3 text-xs font-mono';

/** The transcript of a take, or what is needed to get one. */
export function TranscriptPane({ take, playheadSec, playing, disabled, onJump }: TranscriptPaneProps) {
  const transcript = useIntelligenceStore((s) => s.transcripts.find((t) => t.takeId === take.id));
  const { engineReady, refreshEngine, status, transcribe } = useTakeReviewStore();
  const { pack, refreshPack, install, installing, message } = useLiveFollowStore();
  const now = status[take.id];

  useEffect(() => {
    void refreshEngine();
    void refreshPack();
  }, [refreshEngine, refreshPack, take.id]);

  if (transcript && transcript.segments.length > 0) {
    return (
      <TranscriptWords
        segments={transcript.segments}
        playheadSec={playheadSec}
        playing={playing}
        disabled={disabled}
        onJump={onJump}
      />
    );
  }
  let text = 'No transcript of this take yet.';
  let key = (
    <button type="button" onClick={() => void transcribe(take.id)} className={KEY}>
      {now?.state === 'failed' ? 'TRY AGAIN' : 'MAKE TRANSCRIPT'}
    </button>
  );
  if (engineReady === false) {
    text = pack?.supported === false
      ? 'Speech recognition is not available for this computer.'
      : 'Speech recognition is not installed. It is downloaded once (about 60 MB) and then works without internet.';
    key = pack?.supported === false ? (
      <></>
    ) : (
      <button type="button" disabled={installing} onClick={() => void install().then(refreshEngine)} className={KEY}>
        {installing ? 'INSTALLING…' : 'INSTALL SPEECH RECOGNITION'}
      </button>
    );
  } else if (now?.state === 'working') {
    text = 'Writing down what was said. It waits while you record.';
    key = <></>;
  } else if (now?.state === 'none') {
    text = 'No speech was heard in this take.';
  } else if (now?.state === 'failed') {
    text = `The transcript could not be made: ${now.message}`;
  }
  return (
    <div className="flex flex-col items-center justify-center gap-3 h-full font-mono text-xs text-text-secondary text-center">
      <span role="status">{text}</span>
      {engineReady === false && message && <span className="text-text-muted">{message}</span>}
      {key}
    </div>
  );
}
