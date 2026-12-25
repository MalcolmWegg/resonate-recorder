import { useEffect, useState } from 'react';
import { createPortal } from 'react-dom';
import { refreshFromBackend } from '../../ipc/backendSync';
import { cmdEditTakes, cmdTrackNamesOf } from '../../ipc/batchEdit';
import type { TakeEntry } from '../../ipc/types';
import { useLayoutStore } from '../../stores/layoutStore';
import { useTakesStore } from '../../stores/takesStore';
import { useTransportStore } from '../../stores/transportStore';
import { Choice, Field, INPUT } from './BatchEditFields';
import { asRequest, sameNumber, UNTOUCHED, withFlag, type Flag, type Form } from './batchEditForm';

interface Props {
  takes: TakeEntry[];
  onCancel: () => void;
  onDone: () => void;
}

const FLAGS = [
  ['circled', 'CIRCLED'],
  ['wildTrack', 'WILD'],
  ['falseTake', 'FALSE'],
] as const;
const ON_OFF: Array<[Flag, string]> = [
  ['leave', 'LEAVE'],
  ['on', 'ON'],
  ['off', 'OFF'],
];
const NOTES: Array<[Form['notesHow'], string]> = [
  ['leave', 'LEAVE'],
  ['replace', 'REPLACE'],
  ['add', 'ADD'],
  ['clear', 'CLEAR'],
];

/** Change what is chosen in all of these takes. What is left alone stays as it is in each. */
export function BatchEditModal({ takes, onCancel, onDone }: Props) {
  const [form, setForm] = useState<Form>(UNTOUCHED);
  const [names, setNames] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const log = useTakesStore((s) => s.takes);
  const rolling = useTransportStore((s) => s.transport === 'recording');
  const change = (patch: Partial<Form>) => setForm((f) => ({ ...f, ...patch }));

  useEffect(() => {
    let here = true;
    cmdTrackNamesOf(takes.map((t) => t.id))
      .then((n) => here && setNames(n ?? []))
      .catch((e) => here && setError(`The track names cannot be read: ${String(e)}`));
    return () => {
      here = false;
    };
  }, [takes]);
  useEffect(() => {
    const esc = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.stopPropagation();
      onCancel();
    };
    window.addEventListener('keydown', esc, true);
    return () => window.removeEventListener('keydown', esc, true);
  }, [onCancel]);

  const count = takes.length === 1 ? '1 TAKE' : `${takes.length} TAKES`;
  const req = asRequest(form, takes);
  const twice = sameNumber(form, takes, log);
  const apply = async () => {
    if (!req || busy) return;
    setBusy(true);
    try {
      const said = await cmdEditTakes(req);
      if (said) useLayoutStore.getState().setStatusMessage(said);
      await refreshFromBackend().catch(() => undefined);
      onDone();
    } catch (e) {
      setError(`NOTHING CHANGED: ${String(e)}`);
      setBusy(false);
    }
  };
  const content = (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={`Edit ${count}`}
      className="fixed inset-0 z-50 bg-black/80 flex items-center justify-center p-4"
    >
      <div className="bg-bg-panel border-2 border-border-active p-4 max-w-lg w-full max-h-full overflow-y-auto flex flex-col gap-3 font-mono text-xs">
        <div className="font-bold uppercase text-border-active">EDIT {count}</div>
        <div className="text-text-secondary">What you leave empty stays as it is in each take.</div>
        <Field label="SCENE">
          <input
            aria-label="New scene"
            value={form.scene}
            onChange={(e) => change({ scene: e.target.value })}
            className={INPUT}
          />
        </Field>
        <Field label="ROLL">
          <input
            aria-label="New roll"
            value={form.roll}
            onChange={(e) => change({ roll: e.target.value })}
            className={INPUT}
          />
        </Field>
        <Field label="NOTES">
          <Choice
            label="Notes"
            value={form.notesHow}
            options={NOTES}
            onPick={(notesHow) => change({ notesHow })}
          />
          {(form.notesHow === 'replace' || form.notesHow === 'add') && (
            <input
              aria-label="New notes"
              value={form.notes}
              onChange={(e) => change({ notes: e.target.value })}
              className={INPUT}
            />
          )}
        </Field>
        {FLAGS.map(([key, label]) => (
          <Field key={key} label={label}>
            <Choice
              label={label}
              value={form[key]}
              options={ON_OFF}
              onPick={(v) => setForm((f) => withFlag(f, key, v))}
            />
          </Field>
        ))}
        {names.length > 0 && (
          <div role="group" aria-label="Track names" className="flex flex-col gap-1">
            <div className="text-text-secondary">TRACK NAMES</div>
            {names.map((n) => (
              <Field key={n} label={n}>
                <input
                  aria-label={`New name of ${n}`}
                  value={form.names[n] ?? ''}
                  onChange={(e) => change({ names: { ...form.names, [n]: e.target.value } })}
                  className={INPUT}
                />
              </Field>
            ))}
          </div>
        )}
        {form.roll.trim() && (
          <div className="text-text-secondary">
            The files move into the folder of roll {form.roll.trim()} on both drives. They keep their
            names.
          </div>
        )}
        {twice && (
          <div role="status" className="text-status-warn">
            More than one take will be {twice}
          </div>
        )}
        {rolling && req && (
          <div className="text-status-warn">A TAKE IS ROLLING: THE FILES FOLLOW AFTER STOP</div>
        )}
        {error && (
          <div role="alert" className="text-status-rec">
            {error}
          </div>
        )}
        <div className="flex items-center justify-end gap-2 pt-1">
          <button type="button" onClick={onCancel} className="hw-key px-3 min-h-[38px] text-[11px]">
            CANCEL
          </button>
          <button
            type="button"
            onClick={() => void apply()}
            disabled={!req || busy}
            className="hw-key px-3 min-h-[38px] text-[11px] border-border-active text-border-active font-bold disabled:opacity-40"
          >
            CHANGE {count}
          </button>
        </div>
      </div>
    </div>
  );
  return createPortal(content, document.body);
}
