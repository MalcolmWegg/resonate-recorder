/** Unpacked songs leave the memory, the one not used for the longest time first. */
import { expect, it, vi } from 'vitest';

vi.mock('../ipc/playbackAudioEngine', () => ({
  getAudioContext: () => ({
    decodeAudioData: async (b: ArrayBuffer) => ({
      length: b.byteLength,
      numberOfChannels: 2,
      sampleRate: 48000,
      duration: 1,
      getChannelData: () => new Float32Array(b.byteLength),
    }),
  }),
}));

import { cueHasAudio, loadCueFile, makeRoom } from '../ipc/showPlayer';

it('drops the oldest song first, but none in use and none that cannot come back', async () => {
  // 8000 bytes unpacked each.
  const song = { arrayBuffer: async () => new ArrayBuffer(1000) } as Blob;
  const ids = ['a', 'b', 'c', 'd', 'e'];
  for (const id of ids) await loadCueFile(id, song);
  const left = () => ids.filter(cueHasAudio).join('');
  makeRoom(40_000, [], () => true);
  expect(left()).toBe('abcde');
  makeRoom(24_000, ['a'], (id) => id !== 'b');
  expect(left()).toBe('abe');
  makeRoom(16_000, [], () => true);
  // "a" was used after "b" and "e".
  expect(left()).toBe('ae');
  makeRoom(0, ['a', 'e'], () => true);
  expect(left()).toBe('ae');
});
