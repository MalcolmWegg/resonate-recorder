import { useState } from 'react';
import type { ActiveView, UiScale } from '../../ipc/types';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useLayoutStore } from '../../stores/layoutStore';
import { useSlateStore } from '../../stores/slateStore';
import { useTransportStore } from '../../stores/transportStore';
import { DpcTelemetryPill } from './DpcTelemetryPill';
import { DriveStatusPills } from './DriveStatusPills';

const VIEWS: Array<{ id: ActiveView; label: string }> = [
  { id: 'cart', label: 'CART' },
  { id: 'mixer', label: 'MIXER' },
  { id: 'sides', label: 'SCRIPT' },
  { id: 'patchbay', label: 'I/O MATRIX' },
  { id: 'playback', label: 'PLAYBACK' },
  { id: 'reports', label: 'REPORTS & DPC' },
  { id: 'settings', label: 'SETTINGS' },
];

const SCALES: UiScale[] = [85, 100, 115, 130];

export function TitleBar() {
  const [menuOpen, setMenuOpen] = useState(false);
  const project = useSlateStore((s) => s.project);
  const { sampleRate, bitDepth, prepMode, togglePrepMode } = useTransportStore();
  const {
    activeView,
    setActiveView,
    theme,
    toggleTheme,
    uiScale,
    setUiScale,
    guestLocked,
    toggleGuestLock,
    toggleShortcutsOpen,
  } = useLayoutStore();
  const { sidesDrawerOpen, toggleSidesDrawer } = useIntelligenceStore();

  const cycleScale = () => {
    const next = SCALES[(SCALES.indexOf(uiScale) + 1) % SCALES.length];
    setUiScale(next);
  };

  return (
    <header className="flex items-center justify-between gap-2 px-2 py-1 bg-bg-panel border-b border-border-hard">
      <div className="flex items-center gap-2 min-w-0">
        <div className="flex items-center gap-1.5 pr-2 border-r border-border-hard">
          <span className="inline-block w-2.5 h-2.5 bg-status-rec" />
          <span className="font-mono text-xs font-bold tracking-wider uppercase text-text-primary">
            RESONATE
          </span>
          <span className="font-mono text-[11px] text-text-secondary truncate max-w-[110px]">
            {project}
          </span>
        </div>

        <nav className="flex items-center gap-1" aria-label="Primary Views">
          {VIEWS.map((v) => {
            const active = activeView === v.id;
            return (
              <button
                key={v.id}
                type="button"
                onClick={() => setActiveView(v.id)}
                className={`hw-key px-2.5 min-h-[32px] text-[11px] ${
                  active ? 'border-border-active text-border-active bg-bg-inset' : 'text-text-secondary'
                }`}
              >
                {v.label}
              </button>
            );
          })}
          <button
            type="button"
            onClick={toggleSidesDrawer}
            className={`hw-key px-2.5 min-h-[32px] text-[11px] ${
              sidesDrawerOpen
                ? 'border-status-accent text-status-accent bg-bg-inset'
                : 'text-text-secondary'
            }`}
            title="Q65: Toggle Production Sides Drawer"
          >
            SIDES
          </button>
        </nav>
      </div>

      <div className="flex items-center gap-1.5 flex-shrink-0 relative">
        <span className="hidden xl:inline font-mono text-[11px] text-text-secondary tabular-nums px-1">
          {sampleRate / 1000}kHz/{bitDepth}b
        </span>
        <DpcTelemetryPill />
        <DriveStatusPills />
        <button
          type="button"
          onClick={toggleTheme}
          className="hw-key px-2 min-h-[30px] text-[10px]"
          title="Q107: Toggle Sun / Exterior Daylight Mode"
        >
          {theme === 'dark' ? 'SUN' : 'DARK'}
        </button>

        {/* Q64: Compact overflow menu for secondary controls (PREP, UI SCALE, PIN, SHORTCUTS) */}
        <button
          type="button"
          aria-label="More Controls"
          aria-expanded={menuOpen}
          onClick={() => setMenuOpen((v) => !v)}
          className={`hw-key px-2 min-h-[30px] text-xs font-mono ${
            menuOpen || prepMode || guestLocked ? 'border-border-active text-border-active' : 'text-text-secondary'
          }`}
          title="Secondary Controls (Prep, UI Scale, Guest PIN, Shortcuts)"
        >
          ⋮
        </button>

        {menuOpen && (
          <div
            role="menu"
            aria-label="Secondary Top Bar Controls"
            className="absolute right-0 top-[36px] z-50 w-[196px] bg-bg-panel border border-border-hard p-1.5 flex flex-col gap-1 font-mono text-[11px]"
          >
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                togglePrepMode();
                setMenuOpen(false);
              }}
              className={`hw-key px-2 py-1.5 text-left ${
                prepMode ? 'border-status-warn text-status-warn' : 'text-text-secondary'
              }`}
            >
              MODE: {prepMode ? 'PREP ON' : 'LIVE'}
            </button>
            <button
              type="button"
              role="menuitem"
              onClick={cycleScale}
              className="hw-key px-2 py-1.5 text-left text-text-secondary"
            >
              UI SCALE: {uiScale}%
            </button>
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                toggleGuestLock();
                setMenuOpen(false);
              }}
              className={`hw-key px-2 py-1.5 text-left ${
                guestLocked ? 'border-status-warn text-status-warn' : 'text-text-secondary'
              }`}
            >
              GUEST PIN: {guestLocked ? 'LOCKED' : 'UNLOCKED'}
            </button>
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                toggleShortcutsOpen();
                setMenuOpen(false);
              }}
              className="hw-key px-2 py-1.5 text-left text-text-secondary"
            >
              SHORTCUTS (? / F1)
            </button>
          </div>
        )}
      </div>
    </header>
  );
}
