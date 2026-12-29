import { useLayoutStore } from '../../stores/layoutStore';
import { useTakesStore } from '../../stores/takesStore';
import { useTransportStore } from '../../stores/transportStore';
import { LayoutsKey } from './LayoutsKey';

/** Q109: Static status text footer bar (no floating pop-up toasts) + Q84 TAKES drawer toggle. */
export function StatusFooterBar() {
  const { activeView, statusMessage, takeBrowserOpen, toggleTakeBrowser, toggleShortcutsOpen } =
    useLayoutStore();
  const takeCount = useTakesStore((s) => s.takes.length);
  const recording = useTransportStore((s) => s.transport === 'recording');

  return (
    <footer
      aria-label="Cart Status Footer"
      className="flex items-center justify-between gap-2 px-2 py-1 bg-bg-panel border-t border-border-hard font-mono text-[11px]"
    >
      <div className="flex items-center gap-2 min-w-0">
        {activeView === 'cart' && (
          <button
            type="button"
            onClick={toggleTakeBrowser}
            aria-expanded={takeBrowserOpen}
            className={`hw-key px-2.5 py-0.5 text-[10px] font-mono ${
              takeBrowserOpen
                ? 'border-border-active text-border-active bg-bg-inset'
                : 'text-text-secondary'
            }`}
            title="Toggle collapsible Take Browser & Headphone Monitor drawer"
          >
            {takeBrowserOpen ? `▼ TAKES (${takeCount})` : `▲ TAKES (${takeCount})`}
          </button>
        )}
        <span data-testid="status-footer-text" className="text-text-secondary truncate">
          <span className={recording ? 'text-status-rec font-bold' : 'text-text-primary'}>
            {recording ? '● RECORDING' : 'STOPPED'}
          </span>
          {statusMessage ? ` — ${statusMessage}` : ''}
        </span>
      </div>

      <LayoutsKey />
      <button
        type="button"
        onClick={toggleShortcutsOpen}
        className="hw-key px-2 py-0.5 text-[10px] font-mono text-text-secondary flex-shrink-0"
        title="Keyboard Shortcut Cheat-Sheet (? or F1)"
      >
        ? SHORTCUTS
      </button>
    </footer>
  );
}
