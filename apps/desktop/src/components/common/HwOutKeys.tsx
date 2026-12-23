import { useOutputMatrixStore } from '../../stores/outputMatrixStore';

/** HW OUT and LTC OUT switches, showing what really leaves the cart. */
export function HwOutKeys() {
  const { matrix, setEnabled, patchOptions } = useOutputMatrixStore();
  const { enabled, ltcOnly, ltcOutEnabled, liveStreamActive, busRoutes, outputChannels } = matrix;
  const on = enabled || ltcOnly;
  const lost = on && !liveStreamActive;
  const ltcOut = busRoutes.find((r) => r.busId === 'ltc_out')?.physicalChannel ?? 0;
  const sending = ltcOutEnabled && on && !lost && ltcOut > 0 && ltcOut <= outputChannels;
  /** Why LTC OUT is switched on but sends nothing. */
  const missing = !on
    ? 'NEEDS HW OUT'
    : lost
      ? 'STOPPED'
      : ltcOut === 0
        ? 'NOT PATCHED'
        : `NO OUT ${ltcOut} HERE`;
  return (
    <>
      <button
        type="button"
        aria-label="Toggle Hardware Audio Outputs"
        title={
          ltcOnly
            ? 'Timecode came back by itself after the restart. Click to turn on the headphones, mix and IFB as well'
            : undefined
        }
        onClick={() => void setEnabled(!enabled)}
        className={`hw-key min-h-[44px] px-3 text-[11px] font-bold ${
          lost
            ? 'bg-status-rec text-white border-status-rec'
            : enabled
              ? 'bg-status-ok text-bg-base border-status-ok'
              : 'border-status-warn text-status-warn bg-bg-inset'
        }`}
      >
        {lost
          ? 'HW OUT: STOPPED'
          : enabled
            ? 'HW OUT: LIVE'
            : `HW OUT: ${ltcOnly ? 'LTC ONLY' : 'OFF'} — TURN ON`}
      </button>
      <button
        type="button"
        title="Generate SMPTE 12M LTC audio on LTC OUT bus"
        onClick={() => void patchOptions({ ltcOutEnabled: !ltcOutEnabled })}
        className={`hw-key min-h-[44px] px-3 text-[11px] font-bold ${
          sending
            ? 'bg-status-accent text-bg-base border-status-accent'
            : ltcOutEnabled
              ? 'border-status-warn text-status-warn'
              : 'text-text-secondary'
        }`}
      >
        LTC OUT: {sending ? 'ON' : ltcOutEnabled ? missing : 'OFF'}
      </button>
    </>
  );
}
