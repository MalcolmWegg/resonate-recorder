import { createPortal } from 'react-dom';
import { useEscape } from '../../hooks/useEscape';

interface ConfirmDialogProps {
  title: string;
  message: string;
  confirmLabel: string;
  onConfirm: () => void;
  onCancel: () => void;
}

/** Q110: Explicit confirmation dialog reserved strictly for destructive actions (Delete Take, Reset, Close while Rolling). */
export function ConfirmDialog({
  title,
  message,
  confirmLabel,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) {
  useEscape(true, onCancel);
  const content = (
    <div
      role="dialog"
      aria-label={title}
      onClick={onCancel}
      className="fixed inset-0 z-50 bg-black/80 flex items-center justify-center p-4"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="bg-bg-panel border-2 border-status-rec p-4 max-w-sm w-full flex flex-col gap-3 font-mono text-xs"
      >
        <div className="font-bold uppercase text-status-rec">{title}</div>
        <div className="text-text-secondary leading-snug">{message}</div>
        <div className="flex items-center justify-end gap-2 pt-1">
          <button type="button" onClick={onCancel} className="hw-key px-3 py-1.5 text-[11px]">
            CANCEL
          </button>
          <button
            type="button"
            onClick={onConfirm}
            className="hw-key px-3 py-1.5 text-[11px] border-status-rec bg-status-rec text-white font-bold"
          >
            {confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
  return typeof document !== 'undefined' ? createPortal(content, document.body) : content;
}
