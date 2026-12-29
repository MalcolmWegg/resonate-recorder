import { useLayoutStore } from '../../stores/layoutStore';
import { DriverCheckPanel } from './DriverCheckPanel';
import { PlaceByTimecode } from './PlaceByTimecode';
import { PreflightPanel } from './PreflightPanel';
import { RollDeliveryPanel } from './RollDeliveryPanel';
import { SpectrumCanvas } from './SpectrumCanvas';

export function ReportsDiagnosticsView() {
  const setReportModalOpen = useLayoutStore((s) => s.setReportModalOpen);

  return (
    <section
      aria-label="Reports and DPC Diagnostics"
      className="flex flex-col flex-1 min-h-0 overflow-y-auto p-2 gap-2 bg-bg-base"
    >
      <div className="flex items-center justify-between px-2.5 py-2 bg-bg-panel border border-border-hard">
        <span className="font-mono text-xs font-bold uppercase text-text-primary">
          SOUND REPORTS, SPECTRUM / WATERFALL & DPC DIAGNOSTICS
        </span>
        <button
          type="button"
          onClick={() => setReportModalOpen(true)}
          className="hw-key min-h-[38px] px-3 text-xs font-mono border-status-accent text-status-accent"
        >
          OPEN SOUND REPORT GENERATOR (PDF / CSV / ALE / RPP)
        </button>
      </div>

      <SpectrumCanvas />
      <RollDeliveryPanel />
      <PlaceByTimecode />
      {/* Stays at the bottom; the graphs take all the room that is left. */}
      <DriverCheckPanel />
      <PreflightPanel />
    </section>
  );
}
