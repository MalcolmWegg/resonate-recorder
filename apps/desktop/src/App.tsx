import { FirstRunSetupCard } from './components/common/FirstRunSetupCard';
import { StartupScreen } from './components/common/StartupScreen';
import { ShortcutsOverlayModal } from './components/common/ShortcutsOverlayModal';
import { StatusFooterBar } from './components/common/StatusFooterBar';
import { RecStatusBanner } from './components/hero/RecStatusBanner';
import { QcRadarBar } from './components/intelligence/QcRadarBar';
import { TrackTable } from './components/meters/TrackTable';
import { MixerView } from './components/mixer/MixerView';
import { HeadphoneMonitorPanel } from './components/monitor/HeadphoneMonitorPanel';
import { CrosspointMatrix } from './components/patchbay/CrosspointMatrix';
import { PlaybackView } from './components/playback/PlaybackView';
import { ReportsDiagnosticsView } from './components/reports/ReportsDiagnosticsView';
import { SoundReportModal } from './components/reports/SoundReportModal';
import { SettingsView } from './components/settings/SettingsView';
import { SidesDrawer } from './components/sides/SidesDrawer';
import { SidesImportModal } from './components/sides/SidesImportModal';
import { SlateBar } from './components/slate/SlateBar';
import { SlateKeypadModal } from './components/slate/SlateKeypadModal';
import { TakeBrowserTable } from './components/takes/TakeBrowserTable';
import { TimecodePanel } from './components/timecode/TimecodePanel';
import { TitleBar } from './components/top-bar/TitleBar';
import { useHotkeys } from './hooks/useHotkeys';
import { useMeterLoop } from './hooks/useMeterLoop';
import { useShowBeat } from './hooks/useShowBeat';
import { useLiveScriptFollow } from './hooks/useLiveScriptFollow';
import { useSidesAutoFollow } from './hooks/useSidesAutoFollow';
import { useSidesSession } from './hooks/useSidesSession';
import { useLayoutStore } from './stores/layoutStore';
import { useStartupStore } from './stores/startupStore';

export function App() {
  useHotkeys();
  useMeterLoop();
  useShowBeat();
  useSidesSession();
  useSidesAutoFollow();
  useLiveScriptFollow();

  const { activeView, uiScale, takeBrowserOpen, guestLocked, toggleGuestLock } =
    useLayoutStore();
  const ready = useStartupStore((s) => s.ready);
  const isPopoutSides =
    typeof window !== 'undefined' && window.location.search.includes('popout=sides');

  if (!ready) return <StartupScreen />;

  if (isPopoutSides) {
    return (
      <div style={{ fontSize: `${uiScale}%` }} className="h-screen w-screen flex flex-col bg-bg-base text-text-primary overflow-hidden">
        <SidesDrawer mode="full" />
        <SidesImportModal />
      </div>
    );
  }

  return (
    <div
      style={{ fontSize: `${uiScale}%` }}
      className="h-screen w-screen flex flex-col bg-bg-base text-text-primary overflow-hidden"
    >
      <TitleBar />
      <RecStatusBanner />

      <div className="flex flex-1 min-h-0 overflow-hidden">
        <main className="flex flex-col flex-1 min-w-0 min-h-0 overflow-hidden">
          {activeView === 'cart' && (
            <>
              <FirstRunSetupCard />
              <QcRadarBar />
              <TrackTable />
              {takeBrowserOpen && (
                <div className="flex min-h-[190px] max-h-[260px] border-t border-border-hard">
                  <HeadphoneMonitorPanel />
                  <TakeBrowserTable />
                </div>
              )}
              <SlateBar />
            </>
          )}
          {activeView === 'mixer' && <MixerView />}
          {activeView === 'sides' && <SidesDrawer mode="full" />}
          {activeView === 'patchbay' && <CrosspointMatrix />}
          {activeView === 'playback' && <PlaybackView />}
          {activeView === 'reports' && <ReportsDiagnosticsView />}
          {activeView === 'settings' && <SettingsView />}
        </main>
        {activeView !== 'sides' && <SidesDrawer />}
      </div>

      <StatusFooterBar />

      <SlateKeypadModal />
      <TimecodePanel />
      <SoundReportModal />
      <SidesImportModal />
      <ShortcutsOverlayModal />

      {guestLocked && (
        <div
          role="dialog"
          aria-label="Guest Mode Lock"
          className="fixed inset-0 z-50 bg-black/80 flex items-center justify-center p-4"
        >
          <div className="bg-bg-panel border border-status-warn p-4 max-w-sm w-full flex flex-col gap-3 font-mono text-xs">
            <div className="text-status-warn font-bold uppercase">
              CART LOCKED — SETTINGS, TRACKS AND SLATE
            </div>
            <div className="text-text-secondary">
              Space rolls and a double tap of it stops, F9 does both, Ctrl+R rolls, Ctrl+Space stops, F7 and F8 talk.
              There is no PIN: anybody can unlock.
            </div>
            <button
              type="button"
              onClick={toggleGuestLock}
              className="hw-key min-h-[44px] border-status-warn text-status-warn"
            >
              UNLOCK
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
