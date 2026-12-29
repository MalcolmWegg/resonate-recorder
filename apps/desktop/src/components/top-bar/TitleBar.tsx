import { useState } from 'react';
import { useMinWidth } from '../../hooks/useMinWidth';
import type { ActiveView, UiScale } from '../../ipc/types';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useLayoutStore } from '../../stores/layoutStore';
import { useSlateStore } from '../../stores/slateStore';
import { useTransportStore } from '../../stores/transportStore';
import { DpcTelemetryPill } from './DpcTelemetryPill';
import { CardPills } from './CardPills';
import { ThirdPill } from './ThirdPill';
import { CheckPill } from './CheckPill';
import { DriveStatusPills } from './DriveStatusPills';
import { PowerPill } from './PowerPill';

const VIEWS: Array<{ id: ActiveView; label: string; short?: string }> = [
  { id: 'cart', label: 'CART' },
  { id: 'mixer', label: 'MIXER' },
  { id: 'sides', label: 'SCRIPT' },
  { id: 'patchbay', label: 'I/O MATRIX', short: 'I/O' },
  { id: 'playback', label: 'PLAYBACK' },
  { id: 'reports', label: 'REPORTS & DPC', short: 'REPORTS' },
  { id: 'settings', label: 'SETTINGS' },
];

const SCALES: UiScale[] = [85, 100, 115, 130];

export function TitleBar() {
  const [menuOpen, setMenuOpen] = useState(false);
  // On a small screen the names give way, so that the drives, the battery and the alarms stay.
  const roomy = useMinWidth(1536);
  const compact = !useMinWidth(1280);
  const project = useSlateStore((s) => s.project);
  const { sampleRate, bitDepth } = useTransportStore();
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

  const keyPad = compact ? 'px-1.5' : 'px-2';

  const cycleScale = () => {
    const next = SCALES[(SCALES.indexOf(uiScale) + 1) % SCALES.length];
    setUiScale(next);
  };

  return (
    <header className="flex items-center justify-between gap-2 px-2 py-1 bg-bg-panel border-b border-border-hard">
      <div className="flex items-center gap-2 min-w-0">
        <div className="flex items-center gap-1.5 pr-2 border-r border-border-hard">
          <span className="inline-block w-2.5 h-2.5 bg-status-rec" />
          {!compact && (
            <span className="font-mono text-xs font-bold tracking-wider uppercase text-text-primary">
              RESONATE
            </span>
          )}
          {roomy && (
            <span className="font-mono text-[11px] text-text-secondary truncate max-w-[110px]">
              {project}
            </span>
          )}
        </div>

        <nav className="flex items-center gap-1" aria-label="Primary Views">
          {VIEWS.map((v) => {
            const active = activeView === v.id;
            return (
              <button
                key={v.id}
                type="button"
                onClick={() => setActiveView(v.id)}
                title={v.label}
                aria-label={v.label}
                className={`hw-key ${keyPad} min-h-[32px] text-[11px] ${
                  active ? 'border-border-active text-border-active bg-bg-inset' : 'text-text-secondary'
                }`}
              >
                {compact ? (v.short ?? v.label) : v.label}
              </button>
            );
          })}
          <button
            type="button"
            onClick={toggleSidesDrawer}
            className={`hw-key ${keyPad} min-h-[32px] text-[11px] ${
              sidesDrawerOpen
                ? 'border-status-accent text-status-accent bg-bg-inset'
                : 'text-text-secondary'
            }`}
            title="Toggle Production Sides Drawer"
          >
            SIDES
          </button>
        </nav>
      </div>

      <div className="flex items-center gap-1.5 flex-shrink-0 relative">
        {roomy && (
          <span className="font-mono text-[11px] text-text-secondary tabular-nums px-1">
            {sampleRate / 1000}kHz/{bitDepth}b
          </span>
        )}
        <DpcTelemetryPill compact={compact} />
        <DriveStatusPills compact={compact} />
        <CardPills />
        <ThirdPill />
        <CheckPill />
        <PowerPill />
        <button
          type="button"
          onClick={toggleTheme}
          className="hw-key px-2 min-h-[30px] text-[10px]"
          title="Toggle Sun / Exterior Daylight Mode"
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
            menuOpen || guestLocked ? 'border-border-active text-border-active' : 'text-text-secondary'
          }`}
          title="Secondary Controls (UI Scale, Guest Lock, Shortcuts)"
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
              GUEST LOCK: {guestLocked ? 'ON' : 'OFF'}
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
