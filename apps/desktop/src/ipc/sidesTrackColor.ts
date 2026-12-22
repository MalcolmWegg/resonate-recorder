import type { TrackInfo } from './types';

/** Lav-track colours used by the Sides drawer, the pop-out and the LAN companion. */
export const TRACK_PALETTE = ['#00838F', '#2E7D32', '#E65100', '#1565C0', '#6A1B9A', '#AD1457'];
export const UNMATCHED_COLOR = '#555555';

export function trackForCharacter(character: string, tracks: TrackInfo[]): TrackInfo | undefined {
  const name = character.toUpperCase();
  return tracks.find((t) => t.name.toUpperCase().includes(name));
}

export function trackColor(track: TrackInfo | undefined): string {
  return track ? TRACK_PALETTE[track.index % TRACK_PALETTE.length] : UNMATCHED_COLOR;
}

export function channelPill(track: TrackInfo | undefined): string | null {
  return track ? `CH ${String(track.number).padStart(2, '0')}` : null;
}
