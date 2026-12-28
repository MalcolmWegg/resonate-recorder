import { useCallback, useEffect, useRef, useState } from 'react';
import { cmdGetBridges, cmdSetBridges, type Bridges, type BridgeSettings } from '../../ipc/bridges';

const LOOK_MS = 1000;

/** The bridges as they are, looked at once a second, and orders to them. */
export function useBridges() {
  const [state, setState] = useState<Bridges | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** Counts the orders: an answer from before the last one shows what is no longer so. */
  const turn = useRef(0);
  /** Orders without an answer yet. What is read meanwhile may be from before them. */
  const waiting = useRef(0);

  const ask = useCallback((what: () => Promise<Bridges | null>, isOrder = true) => {
    if (!isOrder && waiting.current > 0) return Promise.resolve();
    if (isOrder) {
      turn.current += 1;
      waiting.current += 1;
    }
    const mine = turn.current;
    return what()
      .then((s) => {
        if (mine !== turn.current || !s) return;
        setState(s);
        if (isOrder) setError(null);
      })
      .catch((e) => setError(String(e)))
      .finally(() => {
        if (isOrder) waiting.current -= 1;
      });
  }, []);

  useEffect(() => {
    void ask(cmdGetBridges, false);
    const timer = setInterval(() => void ask(cmdGetBridges, false), LOOK_MS);
    return () => clearInterval(timer);
  }, [ask]);

  const change = (part: Partial<BridgeSettings>) => {
    if (!state) return;
    const settings = { ...state.settings, ...part };
    setState({ ...state, settings });
    void ask(() => cmdSetBridges(settings));
  };
  return { state, error, ask, change };
}
