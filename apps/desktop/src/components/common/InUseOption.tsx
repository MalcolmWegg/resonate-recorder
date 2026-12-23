/**
 * The chosen device when the system does not list it: some systems hide a device while it is
 * open, and an unplugged one is gone. Without this the picker would look as if nothing is chosen.
 */
export function InUseOption({ id, listed }: { id: string | null | undefined; listed: { id: string }[] }) {
  if (!id || id === 'none' || listed.some((d) => d.id === id)) return null;
  return <option value={id}>{id.replace(/^out:/, '')} [Current]</option>;
}
