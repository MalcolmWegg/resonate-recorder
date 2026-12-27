import type { Bridges, BridgeSettings, ReceiverSettings } from '../../ipc/bridges';
import { useTracksStore } from '../../stores/tracksStore';
import { Field, HealthLine, Panel, Row } from './BridgeParts';
import { batteryText } from '../meters/radioText';

const BOX = 'bg-bg-inset border border-border-soft px-2 min-h-[38px] min-w-[180px]';

interface Props {
  state: Bridges;
  change: (part: Partial<BridgeSettings['radio']>) => void;
}

/** Radio mic receivers and the track each of their channels belongs to. */
export function RadioPanel({ state, change }: Props) {
  const { on, receivers } = state.settings.radio;
  const tracks = useTracksStore((s) => s.tracks);
  const set = (i: number, part: Partial<ReceiverSettings>) =>
    change({ receivers: receivers.map((r, k) => (k === i ? { ...r, ...part } : r)) });
  const setTrack = (i: number, channel: number, track: number | null) => {
    const next = Array.from({ length: Math.max(receivers[i].tracks.length, channel) }, (_, k) => receivers[i].tracks[k] ?? null);
    next[channel - 1] = track;
    set(i, { tracks: next });
  };
  return (
    <Panel title="RADIO MIC RECEIVERS" on={on} onChange={(next) => change({ on: next })}>
      <div className="text-text-secondary">
        Battery, signal and mute of the transmitters on the track rows. Works with Shure Axient Digital,
        ULX-D and SLX-D, and Sennheiser EW-DX. From firmware 4 on, set its 3rd party access to
        LEGACY in Sennheiser Control Cockpit.
      </div>
      {receivers.map((r, i) => {
        const status = state.status.radio[i];
        return (
          <div key={i} className="border border-border-soft p-2 flex flex-col gap-2">
            <Row label={`RECEIVER ${i + 1}`}>
              <span className="flex gap-1.5">
                <select
                  aria-label={`Maker of receiver ${i + 1}`}
                  value={r.maker}
                  onChange={(e) => set(i, { maker: e.target.value as ReceiverSettings['maker'] })}
                  className={BOX}
                >
                  <option value="shure">SHURE</option>
                  <option value="sennheiser">SENNHEISER EW-DX</option>
                </select>
                <button
                  type="button"
                  aria-label={`Remove receiver ${i + 1}`}
                  onClick={() => change({ receivers: receivers.filter((_, k) => k !== i) })}
                  className="hw-key px-3 min-h-[38px]"
                >
                  ×
                </button>
              </span>
            </Row>
            <Field label="ADDRESS" value={r.address} placeholder="192.168.1.30" onDone={(address) => set(i, { address })} />
            {status && <HealthLine on={on} health={status.health} showHeard={false} />}
            {Object.entries(status?.channels ?? {}).map(([n, c]) => (
              <Row
                key={n}
                label={`CH ${n} · ${c.name || 'NO NAME'} · ${c.linked === false ? 'NO SIGNAL' : `${c.rfDbm ?? '?'} dBm`} · ${batteryText(c) ?? 'BATTERY ?'}`}
              >
                <select
                  aria-label={`Track of receiver ${i + 1} channel ${n}`}
                  value={r.tracks[Number(n) - 1] ?? ''}
                  onChange={(e) => setTrack(i, Number(n), e.target.value === '' ? null : Number(e.target.value))}
                  className={BOX}
                >
                  <option value="">NO TRACK</option>
                  {tracks.map((t) => (
                    <option key={t.index} value={t.index}>
                      {t.number} {t.name}
                    </option>
                  ))}
                </select>
              </Row>
            ))}
          </div>
        );
      })}
      {on && (
        <button
          type="button"
          onClick={() => change({ receivers: [...receivers, { maker: 'shure', address: '', tracks: [] }] })}
          className="hw-key px-3 min-h-[38px] self-start"
        >
          ADD A RECEIVER
        </button>
      )}
    </Panel>
  );
}
