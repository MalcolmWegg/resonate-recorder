# Audio Pipeline Architecture

## 1. The Way of the Sound

Code: `apps/desktop/src-tauri/src/`.

```
interface ──▶ sound callback ──▶ ring (4 s, no locks) ──▶ capture worker ─┬─▶ take: one queue and thread per drive
              (audio_io/)                                                 ├─▶ memory for pre-roll and SAVE LAST; LTC
                                                                          ├─▶ Always-Record, on a thread of its own
                                                                          └─▶ mixer ──▶ output callback
```

| Thread | Job | Priority |
|--------|-----|----------|
| **Sound callback** (`audio_io/capture.rs`) | Meters, and puts the sound into the ring | "Pro Audio" on Windows, real time on Linux; ASIO drivers bring their own |
| **Capture worker** (`run_capture_worker`) | Empties the ring, fills holes with silence, hands the sound on, decodes LTC | High on Linux and macOS, normal on Windows |
| **One per drive** (`drive_writer.rs`) | Writes that drive's copy of the take | The same |
| **Output callback** (`audio_output.rs`) | Mix, headphones, IFB, LTC OUT | Like the sound callback |
| **60 Hz tick** | Sends meters and state to the page | Normal |

An ASIO driver runs in a process of its own (`ASIO_BUILD_GUIDE.md` 2a); its sound arrives through shared memory and takes the same way from there.

---

## 2. Memory

| What | Size |
|------|------|
| Ring between callback and worker | 4 s |
| Pre-roll and SAVE LAST (`live_dsp_bridge.rs`) | The last 60 s, at most 256 MiB. With many channels that is less: about 22 s with 64 at 48 kHz. |
| Queue per drive | 60 s, at most 512 MiB; only filled while that drive is slow |

---

## 3. Rules for the Sound Callback

It never allocates memory, waits for a lock, reads or writes files, prints, sleeps or panics. Allowed are atomics, the ring (`rtrb`) and arithmetic on buffers made before the stream started.

The output callback has one exception: it waits up to half a block for the mixer lock (section 5).

---

## 4. Sound Systems

| System | Where | Notes |
|--------|-------|-------|
| WASAPI | Windows, default | Shared mode, with half a second of reserve against stutter |
| ASIO | Windows, `--features asio` | `ASIO_BUILD_GUIDE.md` |
| ALSA, CoreAudio | Linux, macOS | macOS has only been compiled, not tested |

Tests without an interface feed made-up sound straight into the parts above.

---

## 5. Low-Latency Headphone Monitor Matrix

### Signal Flow

```
┌─────────────────────────────────────────────────────────────────────────┐
│                        MONITOR MATRIX (RT Thread)                       │
│                                                                         │
│  Input Ch 1 ──┬──▶ [PFL] ──▶ [Solo Bus L] ──┐                           │
│  Input Ch 2 ──┼──▶ [PFL] ──▶ [Solo Bus R] ──┤                           │
│  ...          │                              │                           │
│  Input Ch 64 ─┴──▶ [PFL] ──▶ [Solo Bus] ────┤                           │
│                                             │                           │
│  ┌──────────────────────────┐               │                           │
│  │  L-R CART MIX BUS        │               │                           │
│  │  (Stereo Sum, Post-Fader)│               │                           │
│  │                          │               │                           │
│  │  Ch 1 ──▶ Pan L/R ──▶ Σ  │               │                           │
│  │  Ch 2 ──▶ Pan L/R ──▶ Σ  │               │                           │
│  │  ...                     │               │                           │
│  │  Ch 64 ──▶ Pan L/R ──▶ Σ │               │                           │
│  └────────────┬─────────────┘               │                           │
│               │                             │                           │
│               ▼                             ▼                           │
│         ┌─────────────────────────────────────────┐                     │
│         │         MONITOR SELECTOR                │                     │
│         │  ┌─────┐  ┌─────┐  ┌─────┐             │                     │
│         │  │ L-R │  │SOLO │  │ PFL │  (exclusive)│                     │
│         │  └──┬──┘  └──┬──┘  └──┬──┘             │                     │
│         └─────┼─────────┼─────────┼───────────────┘                     │
│               │         │         │                                     │
│               ▼         ▼         ▼                                     │
│         ┌─────────────────────────────┐                                 │
│         │   HEADPHONE OUTPUT (L/R)    │                                 │
│         │   + Dim (-20 dB)            │                                 │
│         │   + Mute                    │                                 │
│         └─────────────────────────────┘                                 │
└─────────────────────────────────────────────────────────────────────────┘
```

### Mix Bus Architecture

```
                    ┌──────────────────────────────────────────┐
                    │         L-R CART MIX BUS (Stereo)        │
                    │                                          │
  Ch 1 ──▶ Gain ──▶ Pan ──▶ ┌───▶ ΣL (accumulator)            │
  Ch 2 ──▶ Gain ──▶ Pan ──▶ │    ΣR (accumulator)            │
  ...                        │                                  │
  Ch 64 ──▶ Gain ──▶ Pan ──▶ ┘    (all in f32, SIMD vectorized)│
                    └──────────────────────────────────────────┘
```

### Solo / PFL / Mute Logic

| State | Behavior | Priority |
|-------|----------|----------|
| **Mute** | Channel contributes nothing to L-R bus or Solo bus | Highest (per-channel) |
| **Solo** | Channel routed to Solo bus (post-fader, post-pan). All non-solo channels muted from L-R bus | Overrides L-R routing |
| **PFL** (Pre-Fader Listen) | Channel routed to Solo bus **pre-fader, pre-pan, pre-mute** (raw input). Does not affect L-R bus | Overrides Solo routing for that channel |
| **L-R (default)** | Channel routed to L-R cart mix bus (post-fader, post-pan) | Default state |

### Monitor Selector

The headphone output source is **exclusive** (one at a time):

1. **L-R Cart Mix** — the stereo mix bus (what is being recorded)
2. **Solo Bus** — sum of all soloed/PFL'd channels
3. **PFL Bus** — alias for Solo bus (PFL channels take precedence over Solo channels)

### Latency Budget

| Stage | Latency |
|-------|---------|
| ADC (WASAPI shared) | ~10 ms (configurable buffer) |
| ADC (WASAPI exclusive) | ~3 ms |
| ADC (ASIO) | ~1–2 ms (driver-dependent) |
| Monitor matrix processing | **0 ms** (in-place, same callback) |
| DAC (headphone out) | ~10 ms (shared) / ~3 ms (exclusive) / ~1–2 ms (ASIO) |
| **Total (WASAPI shared)** | **~20 ms** |
| **Total (ASIO)** | **~2–4 ms** |

### Implementation Notes

- The desktop app mixes in the **output** callback (`bus_matrix.rs`, `monitor_bus.rs`). Recorded tracks never pass through it.
- Every control (solo, PFL, DIM, level, source, gain, HPF, phase, automixer, limiter) lives in the engine state. The 60 Hz tick (`publish_monitor`) hands it to the mixer, so the screen, the companion page and a restart all take the same path.
- A solo or PFL is heard at once, whatever source is selected. The LTC track is never heard, on any bus.
- Input and output may be different devices with their own clocks. `live_bridge.rs` keeps about one input block in reserve and follows drift by at most 0.15 %; with equal clocks sound passes through untouched.
- IFB 1 and IFB 2 take each track after its fader (`PST`, default) or before it (`PRE`), per strip. MUTE cuts both.
- The talkback mic has an input of its own that no track can use (`talkback.rs`). The capture worker silences it in everything it hands on for keeping (takes, pre-roll, Always-Record, Time-Machine, transcripts); only the output mixer gets it.
- `SLATE` adds the mic to Mix L/R, both IFBs and the dimmed headphones (a tone while no mic is chosen). `PRIVATE LINE` adds it to IFB 2 alone, and is refused while IFB 2 shares an output with another bus.
- Track meters show the recorded level (`PRE`) or what the fader leaves of it (`POST`, Q50). Clip lamps always follow the recorded level.
- The callback waits up to half a block for the mixer lock instead of playing silence, so LTC OUT has no holes.

---

*Document version: 1.0 — Resonate Recorder Audio Pipeline*
---

## 6. Headphones on Another Device

Input and outputs may be different devices: WASAPI outputs while recording from ASIO, or the outputs of the same interface. What goes wrong at an output never reaches the recorded tracks.

Recording from two devices at once is not in the app.

---

## 7. Mix-Bus-Only Conditioning
- **Mix-Bus-Only Conditioning (ISOs Stay 100% Bit-Pure):** Optional per-channel **Polarity Flip (`Ø`)**, **80 Hz 2nd-order Butterworth HPF**, and **0–20 ms Delay Alignment** (to time-align Boom vs. digital wireless Lavs like Axient/A20) applied strictly on the internal software Mix L/R bus—zero processing on recorded ISO tracks.
- **ASIO SDK:** never committed to the repo (`ASIO_BUILD_GUIDE.md`).
