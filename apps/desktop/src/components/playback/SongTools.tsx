import { useState } from 'react';
import type { ShowCueItem } from '../../ipc/types';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';
import { usePlayToStore } from '../../stores/playToStore';
import { useSongTools } from '../../stores/songTools';
import { useTransportStore } from '../../stores/transportStore';
import { digitsFrom, formatTc } from '../timecode/tcEntry';
import { NumberField } from '../common/NumberField';
import { PRE_ROLLS, songTc, type PreRoll } from './songGrid';

const NAMES: Record<PreRoll, string> = { off: 'OFF', '2s': '2 S', '4s': '4 S', '1bar': '1 BAR', '2bars': '2 BARS' };
const NUDGE_SEC = 0.01;
const box = 'flex items-center gap-1 bg-bg-inset border border-border-soft px-2 min-h-[42px] font-mono text-xs';
const field = 'bg-bg-panel border border-border-soft px-1 py-0.5 text-center text-text-primary tabular-nums';
const small = 'text-text-muted text-[10px]';
const key = 'hw-key min-h-[42px] px-2.5 text-[11px] font-mono';

/** The timecode at the beginning of the song. */
function StartTc({ cue }: { cue: ShowCueItem }) {
  const edit = useDiagnosticsStore((s) => s.editCue);
  const fps = useTransportStore((s) => s.fps);
  const [text, setText] = useState<string | null>(null);
  const [wrong, setWrong] = useState(false);
  const apply = () => {
    if (text === null) return;
    const digits = digitsFrom(text, 8, false);
    const tc = digits && formatTc(digits, fps === '29.97 DF');
    // The same digits again, or there is no such timecode.
    const fine = tc !== null && songTc(tc, 0, fps) === tc;
    setWrong(!fine);
    if (fine) edit({ ltcOffset: tc });
    setText(null);
  };
  return (
    <label className={box}>
      <span className={small}>START TC</span>
      <input
        aria-label="Timecode at the start of the song"
        value={text ?? cue.ltcOffset}
        onChange={(e) => setText(e.target.value)}
        onBlur={apply}
        onKeyDown={(e) => {
          if (e.key === 'Enter') e.currentTarget.blur();
        }}
        className={`${field} w-24`}
      />
      {wrong && (
        <span role="alert" className="text-status-warn text-[10px]">
          NO SUCH TIMECODE
        </span>
      )}
    </label>
  );
}

/** Tools of the song that is picked: its timecode, beat grid, pre-roll and fades. */
export function SongTools({ cue }: { cue: ShowCueItem }) {
  const edit = useDiagnosticsStore((s) => s.editCue);
  const { preRoll, snap, setPreRoll, toggleSnap } = useSongTools();
  const to = usePlayToStore((s) => s.dto?.settings);
  const offset = cue.beatOffsetSec ?? 0;
  const moveGrid = (sec: number) => edit({ beatOffsetSec: Number(Math.max(0, sec).toFixed(3)) });
  const here = () => moveGrid(useDiagnosticsStore.getState().showPositionSec);
  const hasTc = Boolean(to?.songs && to.songTc > 0);

  return (
    <div role="group" aria-label="Song Tools" className="flex flex-wrap items-center gap-2 p-2 bg-bg-panel border border-border-hard">
      <StartTc key={cue.id} cue={cue} />
      <span className="font-mono text-[10px] text-text-secondary max-w-[190px]">
        {hasTc ? `LTC ON OUT ${to?.songTc}` : 'NOT SENT. CHOOSE AN OUTPUT: SETTINGS, AUDIO ENGINE'}
      </span>
      <div className="flex items-center gap-1">
        <button type="button" disabled={!cue.bpm} onClick={here} title="The playhead is on beat 1 of a bar" className={`${key} disabled:opacity-40`}>
          BEAT 1 HERE
        </button>
        {[-1, 1].map((n) => (
          <button
            key={n}
            type="button"
            disabled={!cue.bpm}
            aria-label={`Beat grid ${n > 0 ? 'later' : 'earlier'}`}
            onClick={() => moveGrid(offset + n * NUDGE_SEC)}
            className={`${key} disabled:opacity-40`}
          >
            {n > 0 ? '+10 MS' : '−10 MS'}
          </button>
        ))}
        <button
          type="button"
          aria-pressed={snap}
          onClick={toggleSnap}
          title="Clicks on the wave, new cue points and the A-B loop go to the nearest beat"
          className={`${key} ${snap ? 'border-status-ok text-status-ok' : 'text-text-muted'}`}
        >
          SNAP
        </button>
      </div>
      <label className={box}>
        <span className={small}>PRE-ROLL</span>
        <select
          aria-label="Pre-roll"
          value={preRoll}
          onChange={(e) => setPreRoll(PRE_ROLLS.find((p) => p === e.target.value) ?? 'off')}
          className="bg-bg-panel border border-border-soft px-1 py-0.5"
        >
          {PRE_ROLLS.map((p) => (
            <option key={p} value={p} disabled={p.includes('bar') && !cue.bpm}>
              {NAMES[p]}
            </option>
          ))}
        </select>
      </label>
      {(['fadeInSec', 'fadeOutSec'] as const).map((which) => {
        const name = which === 'fadeInSec' ? 'FADE IN' : 'FADE OUT';
        return (
          <label key={which} className={box}>
            <span className={small}>{name}</span>
            <NumberField
              value={cue[which] ?? 0}
              min={0}
              max={30}
              decimals={1}
              onApply={(v) => edit({ [which]: v })}
              ariaLabel={`${name} seconds`}
              className={`${field} w-12`}
            />
            <span className={small}>S</span>
          </label>
        );
      })}
    </div>
  );
}
