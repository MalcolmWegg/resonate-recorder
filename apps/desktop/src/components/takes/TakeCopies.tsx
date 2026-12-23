import type { TakeEntry } from '../../ipc/types';

/** How many good copies of a take exist, from reading the files back after STOP. */
export function TakeCopies({ take }: { take: Pick<TakeEntry, 'sha256' | 'mirrorVerified'> }) {
  if (take.mirrorVerified === false) {
    return (
      <span
        className="px-1 border border-status-rec text-status-rec text-[10px] font-bold"
        title="The copy on the backup drive is missing or differs from the main drive"
      >
        NO BACKUP
      </span>
    );
  }
  if (!take.sha256) {
    return (
      <span className="text-text-muted text-[10px]" title="Not read back yet">
        --
      </span>
    );
  }
  return take.mirrorVerified ? (
    <span
      className="text-status-ok text-[10px]"
      title="Read back from both drives, and the two are the same"
    >
      2 OK
    </span>
  ) : (
    <span className="text-text-secondary text-[10px]" title="Read back from the main drive only">
      1 OK
    </span>
  );
}
