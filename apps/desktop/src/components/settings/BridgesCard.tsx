import { useCallback, useEffect, useRef, useState } from 'react';
import { cmdGetBridges, cmdSetBridges, type Bridges, type BridgeSettings } from '../../ipc/bridges';
import { MidiPanel } from './MidiPanel';
import { OscPanel } from './OscPanel';
import { RadioPanel } from './RadioPanel';
import { SerialPanel } from './SerialPanel';

const LOOK_MS = 1000;

/** OSC, a MIDI controller and footswitches. */
export function BridgesCard() {
  const [state, setState] = useState<Bridges | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** Counts the orders: an answer from before the last one shows what is no longer so. */
  const turn = useRef(0);

  const ask = useCallback((what: () => Promise<Bridges | null>, isOrder = true) => {
    if (isOrder) turn.current += 1;
    const mine = turn.current;
    return what()
      .then((s) => {
        if (mine !== turn.current || !s) return;
        setState(s);
        if (isOrder) setError(null);
      })
      .catch((e) => setError(String(e)));
  }, []);

  useEffect(() => {
    void ask(cmdGetBridges, false);
    const timer = setInterval(() => void ask(cmdGetBridges, false), LOOK_MS);
    return () => clearInterval(timer);
  }, [ask]);

  if (!state) return error ? <div role="alert" className="text-status-rec">{error}</div> : null;
  const change = (part: Partial<BridgeSettings>) => {
    const settings = { ...state.settings, ...part };
    setState({ ...state, settings });
    void ask(() => cmdSetBridges(settings));
  };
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
