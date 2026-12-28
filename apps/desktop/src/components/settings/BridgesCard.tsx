import { MidiPanel } from './MidiPanel';
import { OscPanel } from './OscPanel';
import { RadioPanel } from './RadioPanel';
import { SerialPanel } from './SerialPanel';
import { useBridges } from './useBridges';

/** Radio mics, a MIDI controller, OSC and footswitches. The console has a page of its own. */
export function BridgesCard() {
  const { state, error, ask, change } = useBridges();
  if (!state) return error ? <div role="alert" className="text-status-rec">{error}</div> : null;
  return (
    <>
      {error && <div role="alert" className="text-status-rec font-mono text-xs">{error}</div>}
      <RadioPanel state={state} change={(radio) => change({ radio: { ...state.settings.radio, ...radio } })} />
      <MidiPanel state={state} change={(midi) => change({ midi: { ...state.settings.midi, ...midi } })} ask={ask} />
      <OscPanel state={state} change={(osc) => change({ osc: { ...state.settings.osc, ...osc } })} />
      <SerialPanel state={state} change={(serial) => change({ serial: { ...state.settings.serial, ...serial } })} />
    </>
  );
}
