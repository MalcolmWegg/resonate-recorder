import { createPortal } from 'react-dom';
import { useEffect } from 'react';

export interface ContextMenuItem {
  label: string;
  danger?: boolean;
  disabled?: boolean;
  onSelect: () => void;
}

interface ContextMenuProps {
  x: number;
  y: number;
  ariaLabel: string;
  items: ContextMenuItem[];
  onClose: () => void;
}

/** Q111: Reusable hardware-styled right-click context menu. */
export function ContextMenu({ x, y, ariaLabel, items, onClose }: ContextMenuProps) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    const onClick = () => onClose();
    window.addEventListener('keydown', onKey);
    window.addEventListener('click', onClick);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('click', onClick);
    };
  }, [onClose]);

  const content = (
    <div
      role="menu"
      aria-label={ariaLabel}
      style={{ left: Math.max(8, x), top: Math.max(8, y) }}
      onClick={(e) => e.stopPropagation()}
      className="fixed z-50 min-w-[180px] bg-bg-panel border border-border-active p-1 flex flex-col gap-0.5 font-mono text-[11px] shadow-xl"
    >
      {items.map((item) => (
        <button
          key={item.label}
          type="button"
          role="menuitem"
          disabled={item.disabled}
          onClick={() => {
            item.onSelect();
            onClose();
          }}
          className={`px-2 py-1.5 text-left border border-transparent hover:border-border-soft hover:bg-bg-raised disabled:opacity-40 ${
            item.danger ? 'text-status-rec font-bold' : 'text-text-primary'
          }`}
        >
          {item.label}
        </button>
      ))}
    </div>
  );
  return typeof document !== 'undefined' ? createPortal(content, document.body) : content;
}
