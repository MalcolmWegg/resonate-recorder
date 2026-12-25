import type { TrackInfo } from '../../ipc/types';

const BY_GROUP: Record<string, 'mix_boom' | 'lavs' | undefined> = {
  mix: 'mix_boom', boom: 'mix_boom', lav: 'lavs', plant: 'lavs',
};

/**
 * What a strip is for the MIX/BOOM and LAVS keys. A name that says it decides; a lav that
 * carries the character's name ("ANNA") is known by the group of its track.
 */
export function stripKind(track: Pick<TrackInfo, 'name' | 'colorGroup'>): 'mix_boom' | 'lavs' | null {
  if (/\b(mix|boom)/i.test(track.name)) return 'mix_boom';
  if (/\b(lav|wire|plant)/i.test(track.name)) return 'lavs';
  return BY_GROUP[track.colorGroup] ?? null;
}
