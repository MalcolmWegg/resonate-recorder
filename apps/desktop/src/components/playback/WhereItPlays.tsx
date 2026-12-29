import { usePlayToStore } from '../../stores/playToStore';

/** Says on which outputs songs, pads, click and thumper are heard. */
export function WhereItPlays() {
  const dto = usePlayToStore((s) => s.dto);
  const s = dto?.settings;
  const own = (name: string, out: number) => (out > 0 ? `${name} ON OUT ${out}` : null);
  const apart = s?.songs ? [own('CLICK', s.click), own('THUMPER', s.thumper), own('SONG TIMECODE', s.songTc)].filter(Boolean).join(', ') : '';
  return (
    <div className="bg-bg-panel border border-border-hard p-2 flex flex-wrap items-center justify-between gap-2 font-mono text-[10px] text-text-secondary">
      <span className="font-bold text-status-warn uppercase">
        {s?.songs
          ? `CUE AND PADS PLAY ON OUT ${s.songsPair}/${s.songsPair + 1} OF THE CART`
          : "CUE, PADS, CLICK AND THUMPER ALL PLAY ON THE COMPUTER'S DEFAULT OUTPUT"}
      </span>
      <span>{s?.songs ? (dto?.outputs ? apart || 'CLICK AND THUMPER TOO' : 'SWITCH HW OUT ON') : 'CHANGE IT IN SETTINGS, AUDIO ENGINE'}</span>
    </div>
  );
}
