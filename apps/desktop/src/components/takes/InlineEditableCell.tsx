import { useState } from 'react';

interface InlineEditableCellProps {
  value: string;
  placeholder?: string;
  onCommit: (next: string) => void;
  className?: string;
}

export function InlineEditableCell({
  value,
  placeholder,
  onCommit,
  className = '',
}: InlineEditableCellProps) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(value);

  if (editing) {
    return (
      <input
        type="text"
        autoFocus
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => {
          onCommit(draft);
          setEditing(false);
        }}
        onKeyDown={(e) => {
          if (e.key === 'Enter') {
            onCommit(draft);
            setEditing(false);
          } else if (e.key === 'Escape') {
            setDraft(value);
            setEditing(false);
          }
        }}
        className="w-full px-1.5 py-0.5 bg-bg-inset border border-border-active text-xs text-text-primary focus:outline-none"
      />
    );
  }

  return (
    <button
      type="button"
      onClick={() => {
        setDraft(value);
        setEditing(true);
      }}
      className={`w-full text-left truncate px-1 py-0.5 hover:bg-bg-raised ${className}`}
      title="Click to edit inline"
    >
      {value || <span className="text-text-muted">{placeholder ?? 'Add note...'}</span>}
    </button>
  );
}
