import { useEffect, useRef, useState } from 'react';
import type { TrackInfo } from '../../ipc/types';
import { useWidth } from '../../hooks/useWidth';
import { useLayoutStore } from '../../stores/layoutStore';
import { useMonitorStore } from '../../stores/monitorStore';
import { inOrder } from '../../stores/trackView';
import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';
import { Guard } from '../common/Guard';
import { CanvasMeter } from './CanvasMeter';
import { MeterScaleHeader } from './MeterScaleHeader';
import { MeterWall } from './MeterWall';
import { TrackRow } from './TrackRow';

/** More standing meters than this get narrow, so that all are seen at once. */
const MANY = 20;

export function TrackTable() {
  const { tracks, displayOrder, armedOnly, toggleArm, setTrackArmed, toggleSolo, reorderTrackDisplay, resetDisplayOrder } = useTracksStore();
  const [dragTrackIdx, setDragTrackIdx] = useState<number | null>(null);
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

  const [box, width] = useWidth<HTMLElement>();
  const isReordered = displayOrder.some((idx, pos) => idx !== pos);
  const visible = inOrder(tracks, displayOrder).filter((t) => !t.hidden && (!armedOnly || (t.armed && !t.ltcChannel)));
  const pinned = visible.filter((t) => t.pinned);

  const row = (track: TrackInfo) => (
    <div
      key={track.index}
      draggable
      onDragStart={(e) => {
        // Swiping over the ARM column must not pick up the row.
        if (swipeArmValueRef.current !== null) e.preventDefault();
        else setDragTrackIdx(track.index);
      }}
      onDragOver={(e) => e.preventDefault()}
      onDrop={() => {
        if (dragTrackIdx !== null) reorderTrackDisplay(dragTrackIdx, track.index);
        setDragTrackIdx(null);
      }}
      onDragEnd={() => setDragTrackIdx(null)}
      className={dragTrackIdx === track.index ? 'opacity-60' : ''}
    >
      <Guard name={`TRACK ${track.number}`} small>
        <TrackRow track={track} onArmSwipeStart={handleArmSwipeStart} onArmSwipeEnter={handleArmSwipeEnter} />
      </Guard>
    </div>
  );

  return (
    <section
      ref={box}
      data-narrow={width < 860}
      aria-label="Track Metering Bank"
      className="flex flex-col flex-1 min-h-0 bg-bg-base"
    >
      <MeterScaleHeader />
      {isReordered && (
        <div className="flex items-center justify-between px-2 py-0.5 bg-bg-raised border-b border-border-hard font-mono text-[10px]">
          <span className="text-status-accent">
            CUSTOM DISPLAY ORDER ACTIVE (BWF poly WAV channel order remains fixed 1..{tracks.length})
          </span>
          <button
            type="button"
            onClick={resetDisplayOrder}
            className="hw-key px-2 py-0.5 text-[10px] text-text-secondary hover:text-text-primary"
          >
            RESET ORDER
          </button>
        </div>
      )}

      {meterOrientation === 'horizontal' ? (
        <>
          {pinned.length > 0 && (
            <div aria-label="Pinned Tracks" className="shrink-0 max-h-[50%] overflow-y-auto border-b-2 border-border-active">
              {pinned.map(row)}
            </div>
          )}
          <div className="flex-1 min-h-0 overflow-y-auto">{visible.filter((t) => !t.pinned).map(row)}</div>
        </>
      ) : visible.length > MANY ? (
        <MeterWall tracks={visible} locked={isRecording} />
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
