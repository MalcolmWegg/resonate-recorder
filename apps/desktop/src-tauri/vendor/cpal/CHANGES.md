# What is changed here

This is cpal 0.15.3 (Apache-2.0, see LICENSE) as published on crates.io, without its examples.
Only `src/host/alsa/mod.rs` (Linux) is changed. Every change is marked `PATCHED`:

1. An overrun of an input is announced by ALSA as `POLLERR`. cpal took that for a broken stream
   and repeated the error for ever; the recorder then had to close and open the device, which
   cost about 0.3 s of sound each time. Now the input is prepared and started again at once,
   and its time stamps start over, so the recorder knows where sound is missing.
2. `BufferSize::Fixed` for an input keeps the 25 ms pieces and only makes the buffer longer, so a
   stalled computer does not lose sound. A device with less room gives what it has.
3. An input hands over at most 16 384 frames at once.
4. A time stamp out of order is no longer a panic.

Outputs, Windows and macOS are as published.
