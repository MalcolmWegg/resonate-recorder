import { useEffect } from 'react';
import { handOverCues } from '../../ipc/showPlayer';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';
import { useOutputMatrixStore } from '../../stores/outputMatrixStore';
import { usePlayToStore, type PlayTo } from '../../stores/playToStore';
import { Row, Section } from './BridgeParts';

interface PickProps<T extends string | number> {
  label: string;
  value: T;
  options: Array<[T, string]>;
  onChange: (value: T) => void;
}

function Pick<T extends string | number>({ label, value, options, onChange }: PickProps<T>) {
  return (
    <Row label={label}>
      <select
        aria-label={label}
        value={value}
        onChange={(e) => {
          const picked = options.find(([v]) => String(v) === e.target.value);
          if (picked) onChange(picked[0]);
        }}
        className="bg-bg-inset border border-border-soft px-2 min-h-[38px] min-w-[240px] max-w-[360px]"
      >
        {options.map(([v, name]) => (
          <option key={v} value={v}>
            {name}
          </option>
        ))}
      </select>
    </Row>
  );
}

const TAKES: Array<[PlayTo['takes'], string]> = [
  ['headphones', 'HEADPHONES'],
  ['pair', 'THE MIX ON TWO OUTPUTS'],
  ['tracks', 'EACH TRACK ON ITS OWN OUTPUT'],
];

/** Where takes and songs are played: here, or out of the cart's own outputs into a console. */
export function PlaybackOutputsCard() {
  const { dto, error, look, change } = usePlayToStore();
  const { enabled, outputChannels } = useOutputMatrixStore((s) => s.matrix);
  useEffect(() => void look(), [look, enabled, outputChannels]);
  if (!dto) return null;
  const { settings: s, problem } = dto;

  // One that was chosen stays on the list, also when this interface does not have it.
  const count = Math.max(dto.outputs || 32, s.takesPair + 1, s.songsPair + 1, s.firstTrack, s.click, s.thumper, s.songTc ?? 0);
  const outs = Array.from({ length: count }, (_, i) => i + 1);
  const singles = outs.map((n): [number, string] => [n, `OUT ${n}`]);
  const pairs = outs.slice(0, -1).map((n): [number, string] => [n, `OUT ${n}/${n + 1}`]);
  const own: Array<[number, string]> = [[0, 'TOGETHER WITH THE SONG'], ...singles];

  const tc: Array<[number, string]> = [[0, 'NOT SENT'], ...singles];

  /** What plays would go on at the old place. */
  const moveSongs = (part: Partial<PlayTo>) => {
    useDiagnosticsStore.getState().panicCutShow();
    void change(part).then(handOverCues);
  };

  return (
    <Section title="PLAYBACK OUTPUTS">
      <Pick label="TAKES PLAY ON" value={s.takes} options={TAKES} onChange={(takes) => void change({ takes })} />
      {s.takes === 'pair' && (
        <Pick label="OUTPUTS FOR THE MIX" value={s.takesPair} options={pairs} onChange={(takesPair) => void change({ takesPair })} />
      )}
      {s.takes === 'tracks' && (
        <>
          <Pick label="OUTPUT FOR INPUT 1" value={s.firstTrack} options={singles} onChange={(firstTrack) => void change({ firstTrack })} />
          <p className="text-text-secondary">
            A TRACK FROM INPUT 1 PLAYS ON OUT {s.firstTrack}, FROM INPUT 2 ON OUT {s.firstTrack + 1}, AND SO ON. OUTPUTS
            THAT CARRY PHONES, MIX, IFB OR TIMECODE ARE LEFT OUT.
          </p>
        </>
      )}
      <Pick
        label="SONGS AND PADS PLAY ON"
        value={s.songs ? 'cart' : 'computer'}
        options={[
          ['computer', "THIS COMPUTER'S DEFAULT OUTPUT"],
          ['cart', "THE CART'S OUTPUTS"],
        ]}
        onChange={(where) => moveSongs({ songs: where === 'cart' })}
      />
      {s.songs && (
        <>
          <Pick label="OUTPUTS FOR SONGS" value={s.songsPair} options={pairs} onChange={(songsPair) => moveSongs({ songsPair })} />
          <Pick label="CLICK" value={s.click} options={own} onChange={(click) => void change({ click })} />
          <Pick label="THUMPER" value={s.thumper} options={own} onChange={(thumper) => void change({ thumper })} />
          <Pick label="TIMECODE OF THE SONG (LTC)" value={s.songTc ?? 0} options={tc} onChange={(songTc) => moveSongs({ songTc })} />
        </>
      )}
      {(error ?? problem) && (
        <span role="alert" className="text-status-warn">
          {error ?? problem}
        </span>
      )}
    </Section>
  );
}
