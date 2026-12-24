import { useEffect, useState } from 'react';
import { useKeypadKeys } from '../../hooks/useKeypadKeys';
import { useSlateStore } from '../../stores/slateStore';
import { useTakesStore } from '../../stores/takesStore';

const DIGITS = ['7', '8', '9', '4', '5', '6', '1', '2', '3', '0'];
const LETTERS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('');

export function SlateKeypadModal() {
  const { keypadOpen, keypadTarget, keypadInitial, closeKeypad, setScene, setTake } =
    useSlateStore();
  const updateTakeField = useTakesStore((s) => s.updateTakeField);
  const [{ value }, setEntry] = useState({ value: keypadInitial, old: true });
  const edit = (next: (v: string) => string) => setEntry((e) => ({ value: next(e.value), old: false }));
  // While the old value is shown, a digit starts a new number. A letter goes behind it: 12, 12A.
  const type = (key: string) =>
    setEntry((e) => ({ value: e.old && /\d/.test(key) ? key : e.value + key, old: false }));

  useEffect(() => {
    if (!keypadOpen) return;
    setEntry({ value: keypadInitial, old: true });
  }, [keypadOpen, keypadInitial]);

  const isNumericOnly =
    keypadTarget?.kind === 'slate_take' || keypadTarget?.kind === 'take_number';

  const commit = () => {
    if (!keypadTarget) return;
    const clean = value.trim();
    if (!clean) {
      closeKeypad();
      return;
    }
    if (keypadTarget.kind === 'slate_scene') {
      setScene(clean.toUpperCase());
    } else if (keypadTarget.kind === 'slate_take') {
      const n = Number.parseInt(clean, 10);
      if (Number.isFinite(n) && n >= 1) setTake(n);
    } else if (keypadTarget.kind === 'take_scene') {
      updateTakeField(keypadTarget.takeId, { scene: clean.toUpperCase() });
    } else if (keypadTarget.kind === 'take_number') {
      const n = Number.parseInt(clean, 10);
      if (Number.isFinite(n) && n >= 1) updateTakeField(keypadTarget.takeId, { take: n });
    }
    closeKeypad();
  };

  useKeypadKeys(keypadOpen, (key) => {
    if (key === 'Enter') commit();
    else if (key === 'Escape') closeKeypad();
    else if (key === 'Backspace') edit((v) => v.slice(0, -1));
    else if ((isNumericOnly ? /\d/ : /[\w-]/).test(key)) type(key.toUpperCase());
  });

  if (!keypadOpen || !keypadTarget) return null;

  return (
    <div
      role="dialog"
      aria-label="Slate Touch Keypad"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4"
    >
      <div className="bg-bg-panel border border-border-hard w-full max-w-[540px] p-3 flex flex-col gap-3">
        <div className="flex items-center justify-between border-b border-border-soft pb-2">
          <span className="font-mono text-xs font-bold uppercase text-border-active">
            {isNumericOnly ? 'TAKE NUMBER PAD' : 'SCENE SLATE KEYPAD (NUM + A–Z)'}
          </span>
          <button
            type="button"
            onClick={closeKeypad}
            className="hw-key min-w-[44px] min-h-[36px] text-xs"
          >
            ESC
          </button>
        </div>

        <div className="flex items-center gap-2">
          <div
            data-testid="keypad-readout"
            className="flex-1 bg-bg-inset border border-border-active px-3 py-2 font-mono text-2xl font-bold text-text-primary tabular-nums min-h-[48px]"
          >
            {value || '—'}
          </div>
          <button
            type="button"
            onClick={() => edit((v) => v.slice(0, -1))}
            className="hw-key min-w-[64px] min-h-[48px] text-xs"
          >
            BKSP
          </button>
          <button
            type="button"
            onClick={() => edit(() => '')}
            className="hw-key min-w-[64px] min-h-[48px] text-xs text-status-warn"
          >
            CLR
          </button>
        </div>

        <div className="grid grid-cols-5 gap-1.5">
          {DIGITS.map((d) => (
            <button
              key={d}
              type="button"
              onClick={() => type(d)}
              className="hw-key min-h-[48px] min-w-[48px] font-mono text-lg"
            >
              {d}
            </button>
          ))}
        </div>

        {!isNumericOnly && (
          <div className="grid grid-cols-9 gap-1">
            {LETTERS.map((ch) => (
              <button
                key={ch}
                type="button"
                onClick={() => type(ch)}
                className="hw-key min-h-[48px] min-w-[48px] font-mono text-sm text-text-secondary"
              >
                {ch}
              </button>
            ))}
          </div>
        )}

        <div className="flex justify-end gap-2 pt-1 border-t border-border-soft">
          <button
            type="button"
            onClick={closeKeypad}
            className="hw-key min-h-[48px] px-5 text-xs"
          >
            CANCEL
          </button>
          <button
            type="button"
            onClick={commit}
            className="hw-key min-h-[48px] px-6 text-xs bg-status-accent text-text-inverse border-status-accent"
          >
            APPLY
          </button>
        </div>
      </div>
    </div>
  );
}
