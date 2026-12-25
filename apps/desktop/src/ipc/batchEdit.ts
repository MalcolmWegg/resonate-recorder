import { invokeBridge } from './daemonClient';

export interface BatchEdit {
  takeIds: string[];
  /** What is not there stays as it is in each take. */
  scene?: string;
  roll?: string;
  notes?: string;
  notesHow?: 'replace' | 'add';
  circled?: boolean;
  wildTrack?: boolean;
  falseTake?: boolean;
  trackNames?: Array<{ from: string; to: string }>;
}

/** All of the takes or none of them. */
export const cmdEditTakes = (req: BatchEdit) => invokeBridge<string>('edit_takes', { req });
export const cmdTrackNamesOf = (takeIds: string[]) =>
  invokeBridge<string[]>('get_track_names_of', { takeIds });
