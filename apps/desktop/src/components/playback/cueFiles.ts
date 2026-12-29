import { loadCueFile } from '../../ipc/showPlayer';
import { keepSong } from '../../ipc/songFiles';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';

/** Decode dropped/browsed audio files into cues. Returns an error message, or null if all loaded. */
export async function addCueFiles(files: File[]): Promise<string | null> {
  const failed: string[] = [];
  for (const f of files.filter((x) => /\.(wav|mp3|flac)$/i.test(x.name))) {
    const id = `cue-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    try {
      const decoded = await loadCueFile(id, f);
      const store = useDiagnosticsStore.getState();
      const n = store.showCues.length + 1;
      store.addCue({
        id,
        title: `${String(n).padStart(2, '0')} — ${f.name.replace(/\.[^.]+$/, '').toUpperCase()}`,
        bpm: decoded.bpm,
        beatOffsetSec: decoded.beatOffsetSec,
        ltcOffset: '00:00:00:00',
        durationSec: decoded.durationSec,
        peaks: decoded.peaks,
        markers: [{ id: `m-${id}`, label: 'START', sec: 0 }],
        file: keepSong('cue', f),
      });
    } catch (err) {
      failed.push(`${f.name}: ${err instanceof Error ? err.message : String(err)}`);
    }
  }
  return failed.length ? `Could not load ${failed.join('; ')}` : null;
}

export function formatDur(sec: number): string {
  const s = Math.round(sec);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}
