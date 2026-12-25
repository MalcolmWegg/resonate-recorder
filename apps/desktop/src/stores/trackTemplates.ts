import { remember, remembered } from './remember';

/** Track name templates: two built in, the others saved. */
const KEY = 'resonate.trackTemplates.v1';

export interface TrackTemplate {
  name: string;
  trackNames: string[];
}

export function loadTemplates(cartNames: string[]): TrackTemplate[] {
  const builtIn: TrackTemplate[] = [
    {
      name: 'Standard 8ch Narrative',
      trackNames: ['MIX L', 'MIX R', 'BOOM 1', 'BOOM 2', 'LAV 1', 'LAV 2', 'LAV 3', 'LAV 4'],
    },
    { name: 'Cart 16ch Full ISO', trackNames: cartNames },
  ];
  const saved = remembered<TrackTemplate[]>(KEY, []);
  if (!Array.isArray(saved)) return builtIn;
  return [...builtIn.filter((b) => !saved.some((t) => t.name === b.name)), ...saved];
}

export function persistTemplates(templates: TrackTemplate[]): void {
  remember(KEY, templates);
}
