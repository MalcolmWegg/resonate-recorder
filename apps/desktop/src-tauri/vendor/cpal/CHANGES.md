# What is changed here

This is cpal 0.15.3 (Apache-2.0, see LICENSE) as published on crates.io, without its examples.
Every change is marked `PATCHED`. On Linux (`src/host/alsa/mod.rs`):

1. An input that is not read in time goes on and writes over its oldest sound. What is still whole
   is kept. By default ALSA stops the input and throws away all it had.
2. Where a plugin does not allow that, ALSA announces the overrun as `POLLERR`. cpal took that for a
   broken stream and repeated the error for ever; the recorder then had to close and open the
   device, which cost about 0.3 s of sound more. Now the input is prepared and started again at once.
3. `BufferSize::Fixed` for an input keeps the 25 ms pieces and only makes the buffer longer. A
   device with less room gives what it has.
4. An input hands over at most 16 384 frames at once.
5. The age of the sound is at least as much as waits to be read: with some devices `delay` is 0.
6. A time stamp out of order is no longer a panic.

Everywhere: `InputCallbackInfo::after_gap` says that sound was lost right before this packet. Linux
(1 and 2) and Windows (`AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY`, `src/host/wasapi/stream.rs`) know
it, the others always say no.
