import { useLayoutStore } from '../../stores/layoutStore';

type Row = { keys: string; action: string };

const SHORTCUTS: Array<{ title: string; rows: Row[] }> = [
  {
    title: 'RECORD AND TALK (ALWAYS)',
    rows: [
      { keys: 'Space', action: 'Tap = Record, Double Tap = Stop (not while typing)' },
      { keys: 'F9', action: 'Record / Stop' },
      { keys: 'Ctrl/⌘ + R', action: 'Record (works while typing)' },
      { keys: 'Ctrl/⌘ + Space', action: 'Stop' },
      { keys: 'F8', action: 'SLATE: Tap = Stays On, Hold = Talk While Held' },
      { keys: 'F7', action: 'PRIVATE LINE to Boom Op: Tap = Stays On, Hold = Talk' },
    ],
  },
  {
    title: 'PLAYBACK: BOTH LISTS',
    rows: [
      { keys: 'K', action: 'Play / Stop' },
      { keys: 'J / L', action: 'Back / Forward 5 Seconds' },
      { keys: '← / →', action: 'Back / Forward 1 Second' },
      { keys: '↑ / ↓', action: 'Previous / Next in the List' },
      { keys: 'Home', action: 'To the Beginning' },
    ],
  },
  {
    title: 'PLAYBACK: RECORDED TAKES',
    rows: [
      { keys: '1 – 9', action: 'Set the Cue Point Here; Once Set, Play From It' },
      { keys: 'Shift + 1 – 9', action: 'Clear the Cue Point' },
      { keys: '0', action: 'Stop' },
    ],
  },
  {
    title: 'PLAYBACK: SHOW CUES',
    rows: [
      { keys: '1 – 9', action: 'Set a Place in the Song; Once Set, Play From It' },
      { keys: 'Shift + 1 – 9', action: 'Clear the Place' },
      { keys: '0', action: 'Stop Cues and Pads' },
      { keys: 'A', action: 'A-B Loop: Set A, Set B, Off' },
      { keys: 'B', action: 'Tap BPM' },
    ],
  },
  {
    title: 'TAKES AND SLATE',
    rows: [
      { keys: 'Ctrl/⌘ + N / Ctrl/⌘ + Shift + N', action: 'Next / Previous Take Number' },
      { keys: 'Ctrl/⌘ + Shift + C', action: 'Circle the Last Take, or Take It Off' },
      { keys: 'Ctrl/⌘ + F', action: 'Mark False Take & Decrement Take' },
      { keys: 'Ctrl/⌘ + W', action: 'Arm / Disarm Wild Track' },
      { keys: 'Ctrl/⌘ + P', action: 'Toggle Pre-Roll Buffer' },
      { keys: 'Alt + C', action: 'Clear All Red Clip Latches' },
      { keys: 'Ctrl/⌘ + Shift + D', action: 'Restart the Audio Driver (Twice While Recording)' },
    ],
  },
  {
    title: 'SCREENS',
    rows: [
      { keys: 'Ctrl/⌘ + 1 – 7', action: 'Cart, Mixer, Script, I/O, Playback, Reports, Settings' },
      { keys: 'Ctrl/⌘ + B', action: 'Show / Hide the Take List' },
      { keys: 'Ctrl/⌘ + Shift + S', action: 'Show / Hide the Sides' },
      { keys: 'Ctrl/⌘ + Shift + A', action: 'Auto-Follow On / Off' },
      { keys: 'Ctrl/⌘ + Shift + R', action: 'Open Sound Report Generator' },
      { keys: 'Ctrl/⌘ + ,', action: 'Open Settings' },
      { keys: 'Ctrl/⌘ + M', action: 'Toggle Horizontal / Vertical Meters' },
      { keys: 'Enter / Tab (Track Name)', action: 'Jump Inline to Next Track Name' },
      { keys: 'Shift + Click / Drag (ARM)', action: 'Range / Swipe Multi-Track Arming' },
      { keys: '? / F1', action: 'Toggle This Shortcut Cheat-Sheet' },
      { keys: 'Esc', action: 'Dismiss Overlay' },
    ],
  },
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
          {SHORTCUTS.map((group) => (
            <section key={group.title} aria-label={group.title}>
              <h3 className="pt-2 pb-1 text-[10px] font-bold text-status-warn">{group.title}</h3>
              {group.rows.map((s) => (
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
            </section>
          ))}
        </div>
      </div>
    </div>
  );
}
