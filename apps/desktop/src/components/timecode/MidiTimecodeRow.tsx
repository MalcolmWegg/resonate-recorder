import { useBridges } from '../settings/useBridges';
import { HealthLine, PickDevice, Row, Switch } from '../settings/BridgeParts';

/** Timecode from a MIDI port instead of the LTC input. */
export function MidiTimecodeRow() {
  const { state, error, change } = useBridges();
  if (!state) return null;
  const { mtc } = state.settings;
  return (
    <section aria-label="MIDI timecode" className="flex flex-col gap-2 border-t border-border-soft pt-3 text-xs">
      <Row label="TIMECODE OVER MIDI (MTC), INSTEAD OF THE LTC INPUT">
        <Switch label="Timecode over MIDI" on={mtc.on} onChange={(on) => change({ mtc: { ...mtc, on } })} />
      </Row>
      {mtc.on && (
        <PickDevice
          label="COMES FROM"
          value={mtc.input}
          options={state.midiInputs}
          onChange={(input) => change({ mtc: { ...mtc, input } })}
        />
      )}
      <HealthLine on={mtc.on} health={state.status.mtc} />
      {error && (
        <div role="alert" className="font-bold text-status-warn">
          {error}
        </div>
      )}
    </section>
  );
}
