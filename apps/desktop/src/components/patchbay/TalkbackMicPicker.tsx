import { getLatestMeterFrame } from '../../ipc/meterBus';
import { useOutputMatrixStore } from '../../stores/outputMatrixStore';
import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';
import { CanvasMeter } from '../meters/CanvasMeter';

const PICK_REFUSED = 'TALKBACK_INPUT';

/** The input of the mixer's own mic (SLATE and PL IFB). No track may use it but the slate track. */
export function TalkbackMicPicker() {
  const talkbackInput = useOutputMatrixStore((s) => s.matrix.talkbackInput);
  const setTalkbackInput = useOutputMatrixStore((s) => s.setTalkbackInput);
  const tracks = useTracksStore((s) => s.tracks);
  const isRecording = useTransportStore((s) => s.transport === 'recording');

  const onInterface = getLatestMeterFrame().inputPeaksDbfs?.length || 64;
  const inputs = Array.from({ length: Math.max(onInterface, (talkbackInput ?? -1) + 1) }, (_, i) => i);

  const pick = async (input: number | null) => {
    const { pushBanner, dismissBanner } = useTransportStore.getState();
    try {
      await setTalkbackInput(input);
      dismissBanner(PICK_REFUSED);
    } catch (err) {
      pushBanner({ id: `b-${PICK_REFUSED}`, severity: 'WARNING', code: PICK_REFUSED, message: String(err) });
    }
  };

  return (
    <label
      className="flex items-center gap-2 font-mono text-[11px] text-text-secondary"
      title="Your own mic for SLATE and PL IFB. PL IFB is never recorded, SLATE only on the track you choose for it"
    >
      TALKBACK MIC
      <select
        aria-label="Talkback Mic Input"
        disabled={isRecording}
        value={talkbackInput ?? -1}
        onChange={(e) => {
          const input = Number(e.target.value);
          void pick(input < 0 ? null : input);
        }}
        className="bg-bg-inset border border-border-hard text-text-primary text-xs px-2 min-h-[44px] max-w-[190px]"
      >
        <option value={-1}>NONE (SLATE = TONE)</option>
        {inputs.map((input) => {
          const user = tracks.find((t) => t.inputSource === input && !t.slate);
          return (
            <option key={input} value={input} disabled={Boolean(user)}>
              IN {input + 1}
              {user ? ` (track ${user.number} ${user.name})` : ''}
            </option>
          );
        })}
      </select>
      {talkbackInput !== null && (
        <span className="w-[90px]">
          <CanvasMeter channelIndex={talkbackInput} orientation="horizontal" armed source="input" />
        </span>
      )}
    </label>
  );
}
