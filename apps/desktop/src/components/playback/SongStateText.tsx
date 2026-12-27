import type { SongState } from '../../stores/diagnosticsStore';

/** Why a song cannot be played yet, or no more. */
export function SongStateText({ state }: { state: SongState | undefined }) {
  if (!state) return null;
  return (
    <span className={`font-mono text-[10px] ${state === 'missing' ? 'text-status-rec' : 'text-text-muted'}`}>
      {state === 'missing' ? 'FILE MISSING' : 'LOADING'}
    </span>
  );
}
