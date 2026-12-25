import { useState } from 'react';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { ConfirmDialog } from '../common/ConfirmDialog';
import { ContextMenu } from '../common/ContextMenu';
import type { TakeEntry } from '../../ipc/types';
import { useSlateStore } from '../../stores/slateStore';
import { useTakeSelection } from '../../stores/takeSelectionStore';
import { useTakesStore } from '../../stores/takesStore';
import { useTransportStore } from '../../stores/transportStore';
import { InlineEditableCell } from './InlineEditableCell';
import { TakeCopies } from './TakeCopies';

interface TakeRowProps {
  take: TakeEntry;
  showRoll: boolean;
  /** The rows of the list, for choosing from one to another. */
  shown: TakeEntry[];
}

export function TakeRow({ take, showRoll, shown }: TakeRowProps) {
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const openKeypad = useSlateStore((s) => s.openKeypad);
  // Only what this row shows: the store changes ten times a second while a take plays.
  const isSelected = useTakesStore((s) => s.selectedTakeId === take.id);
  const isPlaying = useTakesStore((s) => s.playingTakeId === take.id);
  const selecting = useTakeSelection((s) => s.selecting);
  const isChosen = useTakeSelection((s) => s.chosen.has(take.id));
  const { selectTake, toggleCircle, deleteTake, updateTakeField, startTakePlayback, stopTakePlayback } =
    useTakesStore.getState();

  const [menuPos, setMenuPos] = useState<{ x: number; y: number } | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const exportTakeSrtLocal = useIntelligenceStore((s) => s.exportTakeSrtLocal);
  const hasTranscript = useIntelligenceStore((s) => s.transcripts.some((t) => t.takeId === take.id));
  const strike = take.falseTake ? 'line-through text-text-muted' : '';

  return (
    <>
    <tr
      onClick={(e) => {
        const chosen = useTakeSelection.getState();
        const add = e.ctrlKey || e.metaKey;
        if (selecting && e.shiftKey) chosen.extendTo(take.id, shown.map((t) => t.id));
        else if (selecting) chosen.toggle(take.id);
        else if (add) chosen.start(take.id);
        else selectTake(take.id);
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        selectTake(take.id);
        setMenuPos({ x: e.clientX, y: e.clientY });
      }}
      onDoubleClick={() => {
        if (!isRecording && !selecting) startTakePlayback(take.id, isRecording);
      }}
      title={selecting ? 'Click: choose this take. Shift+click: all up to here' : 'Click: select. Double-click: play. Ctrl+click: choose several'}
      className={`border-b border-border-soft font-mono text-xs cursor-pointer ${
        (selecting ? isChosen : isSelected) ? 'bg-bg-raised' : 'bg-bg-panel hover:bg-bg-inset'
      }`}
    >
      {selecting && (
        <td className="px-1.5 py-1">
          <input
            type="checkbox"
            checked={isChosen}
            onClick={(e) => e.stopPropagation()}
            onChange={() => useTakeSelection.getState().toggle(take.id)}
            aria-label={`Choose ${take.scene}-${take.take}`}
            className="w-5 h-5 block"
          />
        </td>
      )}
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
        <TakeCopies take={take} />
      </td>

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
            title="Q86: Toggle Circle Take (re-tags BWF iXML)"
          >
            ★
          </button>
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              updateTakeField(take.id, { wildTrack: !take.wildTrack });
            }}
            aria-label={`Wild Take ${take.scene}-${take.take}`}
            className={`px-1 py-0.5 border text-[10px] ${
              take.wildTrack
                ? 'border-status-wild bg-status-wild/20 text-status-wild font-bold'
                : 'border-border-soft text-text-muted hover:border-status-wild'
            }`}
            title="Q86: Toggle Wild Track flag (re-tags BWF iXML)"
          >
            WILD
          </button>
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              updateTakeField(take.id, { falseTake: !take.falseTake });
            }}
            aria-label={`False Take ${take.scene}-${take.take}`}
            className={`px-1 py-0.5 border text-[10px] ${
              take.falseTake
                ? 'border-status-falseTake bg-status-falseTake/20 text-status-falseTake font-bold'
                : 'border-border-soft text-text-muted hover:border-status-falseTake'
            }`}
            title="Q86: Toggle False Take flag (re-tags BWF iXML)"
          >
            FALSE
          </button>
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
    {menuPos && (
      <ContextMenu
        x={menuPos.x}
        y={menuPos.y}
        ariaLabel={`Take ${take.scene}-${take.take} Context Menu`}
        onClose={() => setMenuPos(null)}
        items={[
          { label: isPlaying ? 'Stop Playback' : 'Play Take', disabled: isRecording, onSelect: () => (isPlaying ? stopTakePlayback() : startTakePlayback(take.id, isRecording)) },
          { label: take.circled ? 'Unmark ★ Circle' : 'Mark ★ Circle', onSelect: () => toggleCircle(take.id) },
          { label: take.falseTake ? 'Clear False Take' : 'Mark False Take', onSelect: () => updateTakeField(take.id, { falseTake: !take.falseTake }) },
          { label: hasTranscript ? 'Export Transcript (.SRT)' : 'Export Transcript (none yet)', disabled: !hasTranscript, onSelect: () => { exportTakeSrtLocal(take.id); } },
          { label: 'Delete Take…', danger: true, disabled: isRecording, onSelect: () => setConfirmDelete(true) },
        ]}
      />
    )}
    {confirmDelete && (
      <ConfirmDialog
        title="Confirm Delete Take"
        message={`Remove ${take.scene}_T${String(take.take).padStart(2, '0')} (${take.filename}) from the take log? The files move to a _DeletedTakes folder beside them, nothing is erased.`}
        confirmLabel="DELETE TAKE"
        onCancel={() => setConfirmDelete(false)}
        onConfirm={() => {
          setConfirmDelete(false);
          deleteTake(take.id);
        }}
      />
    )}
    </>
  );
}
