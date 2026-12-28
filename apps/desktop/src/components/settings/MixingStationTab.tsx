import { cmdTakeConsoleNames, type Bridges, type ConsoleSettings } from '../../ipc/bridges';
import { Field, HealthLine, Panel } from './BridgeParts';
import { ConsoleFeature } from './ConsoleFeature';
import { ConsoleKeys } from './ConsoleKeys';
import { ConsoleNames } from './ConsoleNames';
import { ConsolePatch } from './ConsolePatch';
import { useBridges } from './useBridges';

interface PageProps {
  state: Bridges;
  change: (part: Partial<ConsoleSettings>) => void;
  takeNames: () => void;
}

/** All that the recorder does with the console. Each part has a switch of its own. */
export function MixingStationPage({ state, change, takeNames }: PageProps) {
  const s = state.settings.console;
  const { health, model, inputs, named } = state.status.console;
  return (
    <>
      <Panel title="MIXING STATION" on={s.on} onChange={(on) => change({ on })}>
        <div className="text-text-secondary">
          Mixing Station connects the recorder to your console, for example a dLive or an Avantis. It runs on this
          computer or another one on the network, as its desktop version, with GLOBAL SETTINGS → API: REST /
          WEBSOCKET switched on. The recorder never touches faders, gains, mutes or scenes. It only switches the
          empty mute groups you choose as keys.
        </div>
        <Field label="ADDRESS OF MIXING STATION" value={s.address} placeholder="127.0.0.1:8080" onDone={(address) => change({ address })} />
        <HealthLine on={s.on} health={health} showHeard={false} />
        {s.on && health.connected && <div>{`${model ?? 'CONSOLE'} · ${inputs} INPUTS · ${named} WITH A NAME`}</div>}
      </Panel>
      <ConsolePatch state={state} change={change} />
      <ConsoleNames state={state} change={change} takeNames={takeNames} />
      <ConsoleFeature title="DEAD LINE WARNING" on={s.deadLines} onChange={(deadLines) => change({ deadLines })}>
        A red warning when a channel has sound on the console and nothing at all comes in on its track. Channels
        that are muted or have their fader down are left alone.
      </ConsoleFeature>
      <ConsoleFeature title="CONSOLE CHANGES IN THE TAKE NOTES" on={s.changes} onChange={(changes) => change({ changes })}>
        When somebody changes gain, trim, 48V, pad, polarity or the source of a recorded channel during a take, it
        is written in the notes of that take, with the time.
      </ConsoleFeature>
      <ConsoleFeature title="HEADPHONES FOLLOW THE CONSOLE" on={s.followSolo} onChange={(followSolo) => change({ followSolo })}>
        PFL or solo on the console also turns on PFL for that track here. What you press here stays.
      </ConsoleFeature>
      <ConsoleKeys state={state} change={change} />
    </>
  );
}

export function MixingStationTab() {
  const { state, error, ask, change } = useBridges();
  if (!state) return error ? <div role="alert" className="text-status-rec">{error}</div> : null;
  return (
    <>
      {error && <div role="alert" className="text-status-rec font-mono text-xs">{error}</div>}
      <MixingStationPage
        state={state}
        change={(part) => change({ console: { ...state.settings.console, ...part } })}
        takeNames={() => void ask(cmdTakeConsoleNames)}
      />
    </>
  );
}
