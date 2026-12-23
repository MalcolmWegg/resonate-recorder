import { useOutputMatrixStore } from '../../stores/outputMatrixStore';

/** HW OUT and LTC OUT switches, showing what really leaves the cart. */
export function HwOutKeys() {
  const { matrix, setEnabled, patchOptions } = useOutputMatrixStore();
  const { enabled, ltcOnly, ltcOutEnabled, selectedDeviceId } = matrix;
  const sending = ltcOutEnabled && (enabled || ltcOnly);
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
        onClick={() => void setEnabled(!enabled, selectedDeviceId)}
        className={`hw-key min-h-[44px] px-3 text-[11px] font-bold ${
          enabled
            ? 'bg-status-ok text-bg-base border-status-ok'
            : 'border-status-warn text-status-warn bg-bg-inset'
        }`}
      >
        {enabled ? 'HW OUT: LIVE' : `HW OUT: ${ltcOnly ? 'LTC ONLY' : 'OFF'} — TURN ON`}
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
        {sending ? 'LTC OUT: ON' : ltcOutEnabled ? 'LTC OUT: NEEDS HW OUT' : 'LTC OUT: OFF'}
      </button>
    </>
  );
}
