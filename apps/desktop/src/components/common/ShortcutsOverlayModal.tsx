import { useLayoutStore } from '../../stores/layoutStore';

const SHORTCUTS: Array<{ keys: string; action: string }> = [
  { keys: 'Space / F9', action: 'Toggle Record / Stop (Space safe while typing)' },
  { keys: 'Ctrl/⌘ + R', action: 'Force Start Record (works even while typing)' },
  { keys: 'Ctrl/⌘ + Space', action: 'Force Stop Record' },
  { keys: 'F8', action: 'SLATE: Tap = Stays On, Hold = Talk While Held' },
  { keys: 'F7', action: 'PRIVATE LINE to Boom Op: Tap = Stays On, Hold = Talk' },
  { keys: 'Ctrl/⌘ + P', action: 'Toggle Pre-Roll Buffer' },
  { keys: 'Ctrl/⌘ + F', action: 'Mark False Take & Decrement Take' },
  { keys: 'Ctrl/⌘ + W', action: 'Arm / Disarm Wild Track' },
  { keys: 'Ctrl/⌘ + N / Ctrl/⌘ + Shift + N', action: 'Next / Previous Take' },
  { keys: 'Ctrl/⌘ + M', action: 'Toggle Horizontal / Vertical Meters' },
  { keys: 'Alt + C', action: 'Clear All Red Clip Latches' },
  { keys: 'Ctrl/⌘ + Shift + R', action: 'Open Sound Report Generator' },
  { keys: 'Ctrl/⌘ + ,', action: 'Open Settings' },
  { keys: 'Enter / Tab (Track Name)', action: 'Jump Inline to Next Track Name' },
  { keys: 'Shift + Click / Drag (ARM)', action: 'Range / Swipe Multi-Track Arming' },
  { keys: '? / F1', action: 'Toggle This Shortcut Cheat-Sheet' },
  { keys: 'Esc', action: 'Dismiss Overlay' },
];

/** Q112: Translucent keyboard shortcut cheat-sheet overlay. */
export function ShortcutsOverlayModal() {
  const { shortcutsOpen, setShortcutsOpen } = useLayoutStore();
  if (!shortcutsOpen) return null;

  return (
    <div
      role="dialog"
      aria-label="Keyboard Shortcuts"
      onClick={() => setShortcutsOpen(false)}
      className="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="bg-bg-panel border border-border-hard p-4 max-w-lg w-full flex flex-col gap-2 font-mono text-xs"
      >
        <div className="flex items-center justify-between border-b border-border-soft pb-2">
          <span className="font-bold uppercase text-border-active">
            RESONATE RECORDER — KEYBOARD SHORTCUTS
          </span>
          <button
            type="button"
            onClick={() => setShortcutsOpen(false)}
            className="hw-key px-2 py-0.5 text-[10px]"
          >
            CLOSE (ESC)
          </button>
        </div>

        <div className="grid grid-cols-1 gap-1 max-h-[65vh] overflow-y-auto">
          {SHORTCUTS.map((s) => (
            <div
              key={s.keys}
              className="flex items-center justify-between gap-3 py-1 border-b border-border-soft/50"
            >
              <kbd className="px-1.5 py-0.5 bg-bg-inset border border-border-soft text-text-primary text-[11px] whitespace-nowrap">
                {s.keys}
              </kbd>
              <span className="text-text-secondary text-right text-[11px]">{s.action}</span>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
