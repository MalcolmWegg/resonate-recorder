import type { Bridges, Pin, RemoteKey, SerialSettings } from '../../ipc/bridges';
import { HealthLine, KEY_NAMES, Panel, PickDevice, Row } from './BridgeParts';

const PINS: Array<[Pin, string]> = [
  ['cts', 'CTS (PIN 8)'],
  ['dsr', 'DSR (PIN 6)'],
  ['dcd', 'DCD (PIN 1)'],
  ['ri', 'RI (PIN 9)'],
];
const SPEEDS = [9600, 19200, 38400, 57600, 115200];
const BOX = 'bg-bg-inset border border-border-soft px-2 min-h-[38px] min-w-[180px]';

interface Props {
  state: Bridges;
  change: (part: Partial<SerialSettings>) => void;
}

export function SerialPanel({ state, change }: Props) {
  const serial = state.settings.serial;
  const setPin = (pin: Pin, key: string) => {
    const others = serial.pins.filter((p) => p.pin !== pin);
    change({ pins: key ? [...others, { pin, key: key as RemoteKey }] : others });
  };
  return (
    <Panel title="FOOTSWITCHES AND SERIAL" on={serial.on} onChange={(on) => change({ on })}>
      <div className="text-text-secondary">
        A switch between RTS (pin 7) or DTR (pin 4) and one of the pins below. Do not hold one while you
        turn this on. A small controller can send REC, STOP, CIRCLE, FALSE, WILD, SLATE=1, SLATE=0, PL=1
        and PL=0, one on a line, and is told TALLY REC=1 SLATE=0 PL=0.
      </div>
      <PickDevice label="PORT" value={serial.port} options={state.serialPorts} onChange={(port) => change({ port })} />
      <HealthLine on={serial.on} health={state.status.serial} />
      {serial.on && (
        <>
          <Row label="SPEED">
            <select aria-label="Speed" value={serial.baud} onChange={(e) => change({ baud: Number(e.target.value) })} className={BOX}>
              {SPEEDS.map((s) => <option key={s} value={s}>{s}</option>)}
            </select>
          </Row>
          {PINS.map(([pin, name]) => (
            <Row key={pin} label={name}>
              <select
                aria-label={name}
                value={serial.pins.find((p) => p.pin === pin)?.key ?? ''}
                onChange={(e) => setPin(pin, e.target.value)}
                className={BOX}
              >
                <option value="">NOTHING</option>
                {KEY_NAMES.map(([key, label]) => <option key={key} value={key}>{label}</option>)}
              </select>
            </Row>
          ))}
        </>
      )}
    </Panel>
  );
}
