import { useEffect, useRef } from 'react';
import { useLayoutStore } from '../../stores/layoutStore';
import { useMonitorStore } from '../../stores/monitorStore';
import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';
import { CanvasMeter } from './CanvasMeter';
import { MeterScaleHeader } from './MeterScaleHeader';
import { TrackRow } from './TrackRow';

export function TrackTable() {
  const { tracks, armedOnly, toggleArm, setTrackArmed, toggleSolo } = useTracksStore();
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const soloMode = useMonitorStore((s) => s.soloMode);
  const meterOrientation = useLayoutStore((s) => s.meterOrientation);

  // Q80: Click-and-drag swipe state across the ARM column
  const swipeArmValueRef = useRef<boolean | null>(null);
  useEffect(() => {
    const endSwipe = () => {
      swipeArmValueRef.current = null;
    };
    window.addEventListener('mouseup', endSwipe);
    return () => window.removeEventListener('mouseup', endSwipe);
  }, []);

  const handleArmSwipeStart = (index: number, nextArmed: boolean) => {
    swipeArmValueRef.current = nextArmed;
    setTrackArmed(index, nextArmed, isRecording);
  };

  const handleArmSwipeEnter = (index: number) => {
    if (swipeArmValueRef.current === null) return;
    setTrackArmed(index, swipeArmValueRef.current, isRecording);
  };

  const visible = tracks.filter((t) => !t.hidden && (!armedOnly || (t.armed && !t.ltcChannel)));

  return (
    <section
      aria-label="Track Metering Bank"
      className="flex flex-col flex-1 min-h-0 bg-bg-base"
    >
      <MeterScaleHeader />

      {meterOrientation === 'horizontal' ? (
        <div className="flex-1 overflow-y-auto">
          {visible.map((track) => (
            <TrackRow
              key={track.index}
              track={track}
              onArmSwipeStart={handleArmSwipeStart}
              onArmSwipeEnter={handleArmSwipeEnter}
            />
          ))}
        </div>
      ) : (
        <div className="flex-1 overflow-x-auto flex items-stretch gap-1.5 p-2">
          {visible.map((track) => (
            <div
              key={track.index}
              className={`flex flex-col items-center gap-1 w-[62px] flex-shrink-0 bg-bg-panel border border-border-soft p-1 ${
                track.armed ? '' : 'opacity-55'
              }`}
            >
              <span className="font-mono text-[10px] font-bold text-text-secondary">
                {String(track.number).padStart(2, '0')}
              </span>
              <CanvasMeter channelIndex={track.index} orientation="vertical" armed={track.armed} />
              <span className="font-mono text-[9px] text-text-primary truncate w-full text-center">
                {track.name}
              </span>
              <div className="flex gap-0.5 w-full">
                <button
                  type="button"
                  disabled={isRecording || track.ltcChannel}
                  onClick={(e) => toggleArm(track.index, isRecording, e.shiftKey)}
                  className={`hw-key flex-1 py-1 text-[9px] font-mono ${
                    track.armed ? 'bg-status-rec text-white border-status-rec' : ''
                  }`}
                >
                  R
                </button>
                <button
                  type="button"
                  onClick={(e) => toggleSolo(track.index, soloMode, e.shiftKey)}
                  className={`hw-key flex-1 py-1 text-[9px] font-mono ${
                    track.solo ? 'bg-status-warn text-text-inverse border-status-warn' : ''
                  }`}
                >
                  S
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}
