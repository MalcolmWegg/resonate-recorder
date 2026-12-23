/** Track name templates: two built in, the others saved on this computer. */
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
  try {
    const saved = JSON.parse(window.localStorage?.getItem(KEY) ?? '[]') as TrackTemplate[];
    return [...builtIn.filter((b) => !saved.some((t) => t.name === b.name)), ...saved];
  } catch {
    return builtIn;
  }
}

export function persistTemplates(templates: TrackTemplate[]): void {
  try {
    window.localStorage?.setItem(KEY, JSON.stringify(templates));
  } catch {
    // Storage is full or blocked: the templates still work until the app closes
  }
}
