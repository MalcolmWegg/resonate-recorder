import { useEffect, useState, type ReactNode } from 'react';
import type { Health, RemoteKey } from '../../ipc/bridges';

export const KEY_NAMES: Array<[RemoteKey, string]> = [
  ['record', 'REC'],
  ['stop', 'STOP'],
  ['circle', 'CIRCLE'],
  ['falseTake', 'FALSE TAKE'],
  ['wildTrack', 'WILD'],
  ['slate', 'SLATE (HOLD)'],
  ['privateLine', 'PRIVATE LINE (HOLD)'],
  ['tone', 'TONE'],
  ['clearSolos', 'CLEAR SOLOS'],
];

export function Switch({ label, on, onChange }: { label: string; on: boolean; onChange: (on: boolean) => void }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-label={label}
      onClick={() => onChange(!on)}
      className={`hw-key px-3 min-h-[38px] text-[11px] ${on ? 'border-status-ok text-status-ok' : 'text-text-secondary'}`}
    >
      {on ? 'ON' : 'OFF'}
    </button>
  );
}

export function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-3">
      <span className="text-text-secondary">{label}</span>
      {children}
    </div>
  );
}

interface PickProps {
  label: string;
  value: string | null;
  options: string[];
  onChange: (value: string | null) => void;
}

/** A device. One that was chosen and is not plugged in stays chosen. */
export function PickDevice({ label, value, options, onChange }: PickProps) {
  const all = value && !options.includes(value) ? [value, ...options] : options;
  return (
    <Row label={label}>
      <select
        aria-label={label}
        value={value ?? ''}
        onChange={(e) => onChange(e.target.value || null)}
        className="bg-bg-inset border border-border-soft px-2 min-h-[38px] min-w-[240px] max-w-[360px]"
      >
        <option value="">{options.length ? 'CHOOSE' : 'NONE FOUND'}</option>
        {all.map((name) => (
          <option key={name} value={name}>
            {name}
            {options.includes(name) ? '' : ' (NOT PLUGGED IN)'}
          </option>
        ))}
      </select>
    </Row>
  );
}

interface FieldProps {
  label: string;
  value: string;
  placeholder?: string;
  onDone: (value: string) => void;
}

/** Text that counts when it is finished, not at every letter. */
export function Field({ label, value, placeholder, onDone }: FieldProps) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const done = () => {
    if (text.trim() !== value) onDone(text.trim());
  };
  return (
    <Row label={label}>
      <input
        aria-label={label}
        value={text}
        placeholder={placeholder}
        onChange={(e) => setText(e.target.value)}
        onBlur={done}
        onKeyDown={(e) => {
          if (e.key === 'Enter') done();
        }}
        className="bg-bg-inset border border-border-soft px-2 min-h-[38px] w-[240px]"
      />
    </Row>
  );
}

/** Is it connected, and what came in last. */
/** `showHeard`: also what came in last, to see that a key or a message arrives at all. */
export function HealthLine({ on, health, showHeard = true }: { on: boolean; health: Health; showHeard?: boolean }) {
  if (!on) return null;
  return (
    <div className="bg-bg-inset border border-border-soft p-2 flex flex-col gap-1">
      {health.connected && <span className="text-status-ok font-bold">● CONNECTED</span>}
      {!health.connected && !health.problem && <span className="text-text-secondary">CONNECTING</span>}
      {health.problem && (
        <span role="alert" className="text-status-warn">
          {health.problem}
        </span>
      )}
      {showHeard && (
        <span className="text-text-secondary break-all">LAST RECEIVED: {health.heard ?? 'NOTHING YET'}</span>
      )}
    </div>
  );
}

/** A box without a switch: it is no feature of its own. */
export function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section aria-label={title} className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2 font-mono text-xs">
      <div className="font-bold text-border-active uppercase">{title}</div>
      {children}
    </section>
  );
}

export function Panel({ title, on, onChange, children }: {
  title: string;
  on: boolean;
  onChange: (on: boolean) => void;
  children: ReactNode;
}) {
  return (
    <section aria-label={title} className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2 font-mono text-xs">
      <div className="flex items-center justify-between gap-2">
        <span className="font-bold text-border-active uppercase">{title}</span>
        <Switch label={title} on={on} onChange={onChange} />
      </div>
      {children}
    </section>
  );
}
