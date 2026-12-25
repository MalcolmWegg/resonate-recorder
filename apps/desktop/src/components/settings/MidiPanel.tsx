import { cmdForgetMidiKey, cmdLearnMidiKey, type Bridges, type MidiKey, type MidiSettings } from '../../ipc/bridges';
import { HealthLine, KEY_NAMES, Panel, PickDevice, Row, Switch } from './BridgeParts';

function buttonName({ on }: MidiKey): string {
  if (on.Note) return `NOTE ${on.Note.note} · CH ${on.Note.channel + 1}`;
  if (on.ControlChange) return `CC ${on.ControlChange.controller} · CH ${on.ControlChange.channel + 1}`;
  return '?';
}

interface Props {
  state: Bridges;
  change: (part: Partial<MidiSettings>) => void;
  ask: (what: () => Promise<Bridges | null>) => Promise<void>;
}

export function MidiPanel({ state, change, ask }: Props) {
  const midi = state.settings.midi;
  const { learning } = state.status;
  return (
    <Panel title="MIDI CONTROLLER" on={midi.on} onChange={(on) => change({ on })}>
      <div className="text-text-secondary">
        Machine control (MMC) record and stop work as they are. Teach any other button below.
      </div>
      <PickDevice label="CONTROLLER" value={midi.input} options={state.midiInputs} onChange={(input) => change({ input })} />
      <Row label="MACKIE CONTROL SURFACE (FADERS, ARM, SOLO, MUTE, 8 TRACKS A BANK)">
        <Switch label="Mackie Control surface" on={midi.mackie} onChange={(mackie) => change({ mackie })} />
      </Row>
      {midi.mackie && (
        <PickDevice
          label="LIGHTS, NAMES AND MOTOR FADERS TO"
          value={midi.output}
          options={state.midiOutputs}
          onChange={(output) => change({ output })}
        />
      )}
      <HealthLine on={midi.on} health={state.status.midi} />
      {midi.on && (
        <div className="grid grid-cols-2 gap-x-6 gap-y-1">
          {KEY_NAMES.map(([key, name]) => {
            const taught = midi.keys.find((k) => k.key === key);
            const waits = learning === key;
            return (
              <Row key={key} label={name}>
                <span className="flex items-center gap-1.5">
                  <button
                    type="button"
                    aria-label={`Teach ${name}`}
                    aria-pressed={waits}
                    onClick={() => void ask(() => cmdLearnMidiKey(waits ? null : key))}
                    className={`hw-key px-3 min-h-[38px] text-[11px] ${waits ? 'border-status-warn text-status-warn' : ''}`}
                  >
                    {waits ? 'PRESS THE BUTTON' : taught ? buttonName(taught) : 'LEARN'}
                  </button>
                  {taught && (
                    <button
                      type="button"
                      aria-label={`Forget ${name}`}
                      onClick={() => void ask(() => cmdForgetMidiKey(key))}
                      className="hw-key px-3 min-h-[38px] text-[11px]"
                    >
                      ×
                    </button>
                  )}
                </span>
              </Row>
            );
          })}
        </div>
      )}
    </Panel>
  );
}
