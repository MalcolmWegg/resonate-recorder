import type { TakeEntry } from '../../ipc/types';
import { useSlateStore } from '../../stores/slateStore';
import { useTakesStore } from '../../stores/takesStore';
import { useTransportStore } from '../../stores/transportStore';
import { InlineEditableCell } from './InlineEditableCell';

interface TakeRowProps {
  take: TakeEntry;
  showRoll: boolean;
}

export function TakeRow({ take, showRoll }: TakeRowProps) {
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const openKeypad = useSlateStore((s) => s.openKeypad);
  const {
    selectedTakeId,
    playingTakeId,
    selectTake,
    toggleCircle,
    updateTakeField,
    startTakePlayback,
    stopTakePlayback,
  } = useTakesStore();

  const isSelected = selectedTakeId === take.id;
  const isPlaying = playingTakeId === take.id;
  const strike = take.falseTake ? 'line-through text-text-muted' : '';

  return (
    <tr
      onClick={() => selectTake(take.id)}
      className={`border-b border-border-soft font-mono text-xs ${
        isSelected ? 'bg-bg-raised' : 'bg-bg-panel hover:bg-bg-inset'
      }`}
    >
      <td className="px-1.5 py-1">
        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            openKeypad({ kind: 'take_scene', takeId: take.id }, take.scene);
          }}
          className={`px-1.5 py-0.5 bg-bg-inset border border-border-soft hover:border-border-active font-bold ${strike}`}
        >
          {take.scene}
        </button>
      </td>

      <td className="px-1.5 py-1">
        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            openKeypad({ kind: 'take_number', takeId: take.id }, String(take.take));
          }}
          className={`px-1.5 py-0.5 bg-bg-inset border border-border-soft hover:border-border-active tabular-nums ${strike}`}
        >
          T{String(take.take).padStart(2, '0')}
        </button>
      </td>

      {showRoll && <td className={`px-1.5 py-1 tabular-nums text-text-secondary ${strike}`}>{take.roll}</td>}

      <td className={`px-1.5 py-1 tabular-nums text-text-primary ${strike}`}>{take.tcStart}</td>
      <td className={`px-1.5 py-1 tabular-nums text-text-secondary ${strike}`}>{take.durationTc}</td>
      <td className="px-1.5 py-1 tabular-nums text-text-secondary">{take.trackCount}ch</td>

      <td className="px-1.5 py-1">
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              toggleCircle(take.id);
            }}
            aria-label={`Circle Take ${take.scene}-${take.take}`}
            className={`px-1.5 py-0.5 border text-[10px] font-bold ${
              take.circled
                ? 'border-status-circle bg-status-circle text-text-inverse'
                : 'border-border-soft text-text-muted hover:border-status-circle'
            }`}
          >
            ★
          </button>
          {take.wildTrack && (
            <span className="px-1 py-0.5 border border-status-wild text-status-wild text-[10px]">
              WILD
            </span>
          )}
          {take.falseTake && (
            <span className="px-1 py-0.5 border border-status-falseTake text-status-falseTake text-[10px]">
              FALSE
            </span>
          )}
        </div>
      </td>

      <td className="px-1.5 py-1 max-w-[260px]" onClick={(e) => e.stopPropagation()}>
        <InlineEditableCell
          value={take.notes}
          onCommit={(notes) => updateTakeField(take.id, { notes })}
          className={`font-sans text-xs ${strike}`}
        />
      </td>

      <td className="px-1.5 py-1 text-right">
        <button
          type="button"
          disabled={isRecording}
          onClick={(e) => {
            e.stopPropagation();
            if (isPlaying) stopTakePlayback();
            else startTakePlayback(take.id, isRecording);
          }}
          className={`hw-key px-2 py-0.5 text-[10px] font-mono ${
            isPlaying ? 'border-status-ok text-status-ok' : ''
          }`}
        >
          {isPlaying ? '■' : '▶'}
        </button>
      </td>
    </tr>
  );
}
