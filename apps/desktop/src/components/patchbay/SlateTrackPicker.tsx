import { refreshFromBackend } from '../../ipc/backendSync';
import { cmdSetSlateTrack } from '../../ipc/commands';
import { useOutputMatrixStore } from '../../stores/outputMatrixStore';
import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';

const PICK_REFUSED = 'SLATE_TRACK';

/** The track that records what is said on SLATE. PRIVATE LINE never gets onto it. */
export function SlateTrackPicker() {
  const hasMic = useOutputMatrixStore((s) => s.matrix.talkbackInput !== null);
  const onAll = useOutputMatrixStore((s) => s.matrix.slateOnTracks);
  const patchOptions = useOutputMatrixStore((s) => s.patchOptions);
  const tracks = useTracksStore((s) => s.tracks);
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const chosen = tracks.find((t) => t.slate);

  const pick = async (index: number) => {
    const { pushBanner, dismissBanner } = useTransportStore.getState();
    try {
      await cmdSetSlateTrack(index);
      dismissBanner(PICK_REFUSED);
    } catch (err) {
      pushBanner({ id: `b-${PICK_REFUSED}`, severity: 'WARNING', code: PICK_REFUSED, message: `SLATE TRACK: ${String(err)}` });
    }
    await refreshFromBackend().catch(() => undefined);
  };

  return (
    <>
    <label
      className="flex items-center gap-2 font-mono text-[11px] text-text-secondary"
      title={
        hasMic
          ? 'This track has your voice while SLATE is open, and silence at all other times. PL IFB is never recorded'
          : 'Choose a talkback mic first'
      }
    >
      RECORD SLATE ON
      <select
        aria-label="Slate Track"
        disabled={isRecording || !hasMic}
        value={chosen?.index ?? -1}
        onChange={(e) => void pick(Number(e.target.value))}
        className="bg-bg-inset border border-border-hard text-text-primary text-xs px-2 min-h-[44px] max-w-[190px]"
      >
        <option value={-1}>NO TRACK</option>
        {tracks
          .filter((t) => !t.ltcChannel)
          .map((t) => (
            <option key={t.index} value={t.index}>
              TRACK {t.number} {t.name}
              {!t.slate && t.inputSource >= 0 ? ` (instead of IN ${t.inputSource + 1})` : ''}
            </option>
          ))}
      </select>
      {chosen && !chosen.armed && (
        <span role="status" className="text-status-warn">
          NOT ARMED
        </span>
      )}
    </label>
    <button
      type="button"
      role="switch"
      aria-checked={onAll}
      disabled={isRecording}
      onClick={() => void patchOptions({ slateOnTracks: !onAll })}
      title="SLATE is also added to every armed track, never to the timecode track. Without a talkback mic it is a tone"
      className={`hw-key min-h-[44px] px-3 text-[11px] font-bold disabled:opacity-40 ${
        onAll ? 'border-status-warn text-status-warn' : 'text-text-secondary'
      }`}
    >
      SLATE ON ALL TRACKS: {onAll ? 'ON' : 'OFF'}
    </button>
    </>
  );
}
