import { useTransportStore } from '../stores/transportStore';

/** A take is being recorded: its scene, number and WILD flag are fixed until it stops. */
export function useRolling(): boolean {
  return useTransportStore((s) => s.transport === 'recording');
}
