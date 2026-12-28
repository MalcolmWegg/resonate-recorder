import { useEffect } from 'react';
import { Guard } from './components/common/Guard';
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
import { useUiScale } from './hooks/useUiScale';
import { useHotkeys } from './hooks/useHotkeys';
import { useMeterLoop } from './hooks/useMeterLoop';
import { useShowBeat } from './hooks/useShowBeat';
import { useLiveScriptFollow } from './hooks/useLiveScriptFollow';
import { useSidesAutoFollow } from './hooks/useSidesAutoFollow';
import { useSidesSession } from './hooks/useSidesSession';
import { startSongs } from './ipc/songFiles';
import { isWithoutKept } from './stores/kept';
import { useLayoutStore } from './stores/layoutStore';
import { useStartupStore } from './stores/startupStore';
import { useTransportStore } from './stores/transportStore';

export function App() {
  useUiScale();
  useHotkeys();
  useMeterLoop();
  useShowBeat();
  useSidesSession();
  useEffect(() => startSongs(), []);
  useSidesAutoFollow();
  useLiveScriptFollow();
  useEffect(() => {
    if (!isWithoutKept()) return;
    useTransportStore.getState().pushBanner({
      id: 'b-WINDOW_PLAIN',
      severity: 'WARNING',
      code: 'WINDOW_PLAIN',
      message: 'THE WINDOW FAILED SEVERAL TIMES. It runs with its default layout and without the song list until it opens again. What you had is kept.',
    });
  }, []);

  const { activeView, takeBrowserOpen, guestLocked, toggleGuestLock } = useLayoutStore();
  const ready = useStartupStore((s) => s.ready);
  const isPopoutSides =
    typeof window !== 'undefined' && window.location.search.includes('popout=sides');

  if (!ready) return <StartupScreen />;

  if (isPopoutSides) {
    return (
      <div className="h-screen w-screen flex flex-col bg-bg-base text-text-primary overflow-hidden">
        <Guard name="SIDES">
          <SidesDrawer mode="full" />
        </Guard>
        <Guard name="SIDES IMPORT" small>
          <SidesImportModal />
        </Guard>
      </div>
    );
  }

  return (
    <div className="h-screen w-screen flex flex-col bg-bg-base text-text-primary overflow-hidden">
      <Guard name="TOP BAR" small>
        <TitleBar />
      </Guard>
      <Guard name="MESSAGES" small>
        <RecStatusBanner />
      </Guard>

      <div className="flex flex-1 min-h-0 overflow-hidden">
        <main className="flex flex-col flex-1 min-w-0 min-h-0 overflow-hidden">
          {activeView === 'cart' && (
            <>
              <Guard name="CHECKS" small>
                <QcRadarBar />
              </Guard>
              <Guard name="TRACKS">
                <TrackTable />
              </Guard>
              {takeBrowserOpen && (
                <div className="flex min-h-[190px] max-h-[260px] border-t border-border-hard">
                  <Guard name="HEADPHONES">
                    <HeadphoneMonitorPanel />
                  </Guard>
                  <Guard name="TAKES">
                    <TakeBrowserTable />
                  </Guard>
                </div>
              )}
              <Guard name="TRANSPORT" small>
                <SlateBar />
              </Guard>
            </>
          )}
          {activeView === 'mixer' && (
            <Guard key="mixer" name="MIXER">
              <MixerView />
            </Guard>
          )}
          {activeView === 'sides' && (
            <Guard key="sides" name="SCRIPT">
              <SidesDrawer mode="full" />
            </Guard>
          )}
          {activeView === 'patchbay' && (
            <Guard key="patchbay" name="I/O MATRIX">
              <CrosspointMatrix />
            </Guard>
          )}
          {activeView === 'playback' && (
            <Guard key="playback" name="PLAYBACK">
              <PlaybackView />
            </Guard>
          )}
          {activeView === 'reports' && (
            <Guard key="reports" name="REPORTS">
              <ReportsDiagnosticsView />
            </Guard>
          )}
          {activeView === 'settings' && (
            <Guard key="settings" name="SETTINGS">
              <SettingsView />
            </Guard>
          )}
        </main>
        {activeView !== 'sides' && (
          <Guard name="SIDES" small>
            <SidesDrawer />
          </Guard>
        )}
      </div>

      <Guard name="STATUS LINE" small>
        <StatusFooterBar />
      </Guard>

      <Guard name="KEYPAD" small>
        <SlateKeypadModal />
      </Guard>
      <Guard name="TIMECODE PANEL" small>
        <TimecodePanel />
      </Guard>
      <Guard name="SOUND REPORT" small>
        <SoundReportModal />
      </Guard>
      <Guard name="SIDES IMPORT" small>
        <SidesImportModal />
      </Guard>
      <Guard name="SHORTCUTS" small>
        <ShortcutsOverlayModal />
      </Guard>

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
