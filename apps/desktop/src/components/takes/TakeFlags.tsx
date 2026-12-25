import type { RowDensity, TakeEntry } from '../../ipc/types';
import { useLayoutStore } from '../../stores/layoutStore';
import { useTakesStore } from '../../stores/takesStore';

const SIZE: Record<RowDensity, string> = {
  compact: 'min-h-[22px] px-1.5',
  normal: 'min-h-[30px] px-2.5',
  large: 'min-h-[44px] px-3',
};
const OFF = 'border-border-soft text-text-muted';

/** ★, WILD and, set apart so that a miss does not hit it, FALSE. */
export function TakeFlags({ take }: { take: TakeEntry }) {
  const size = SIZE[useLayoutStore((s) => s.rowDensity)];
  const { toggleCircle, updateTakeField } = useTakesStore.getState();
  const name = `${take.scene}-${take.take}`;

  return (
    // A miss between the keys is not a click on the row either.
    <div className="flex items-center gap-1.5" onClick={(e) => e.stopPropagation()}>
      <button
        type="button"
        onClick={() => toggleCircle(take.id)}
        aria-label={`Circle Take ${name}`}
        className={`${size} border text-[10px] font-bold ${
          take.circled
            ? 'border-status-circle bg-status-circle text-text-inverse'
            : `${OFF} hover:border-status-circle`
        }`}
        title="Circle take: in the list and in the file"
      >
        ★
      </button>
      <button
        type="button"
        onClick={() => updateTakeField(take.id, { wildTrack: !take.wildTrack })}
        aria-label={`Wild Take ${name}`}
        className={`${size} border text-[10px] ${
          take.wildTrack
            ? 'border-status-wild bg-status-wild/20 text-status-wild font-bold'
            : `${OFF} hover:border-status-wild`
        }`}
        title="Wild track: in the list and in the file"
      >
        WILD
      </button>
      <button
        type="button"
        onClick={() => updateTakeField(take.id, { falseTake: !take.falseTake })}
        aria-label={`False Take ${name}`}
        className={`${size} ml-3 border text-[10px] ${
          take.falseTake
            ? 'border-status-falseTake bg-status-falseTake/20 text-status-falseTake font-bold'
            : `${OFF} hover:border-status-falseTake`
        }`}
        title="False take: in the list and in the file"
      >
        FALSE
      </button>
    </div>
  );
}
