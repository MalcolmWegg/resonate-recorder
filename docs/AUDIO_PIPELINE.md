# Audio Pipeline Architecture

## 1. Thread Topology

```
┌─────────────────────────────────────────────────────────────────────────────┐
│                           PROCESS BOUNDARY                                  │
│                                                                             │
│  ┌──────────────────┐    ┌──────────────────┐    ┌──────────────────┐      │
│  │  RT AUDIO        │    │  LTC DECODE      │    │  DUAL-DRIVE      │      │
│  │  CALLBACK        │──▶ │  THREAD          │──▶ │  WRITER THREADS  │      │
│  │  (Highest Prio)  │    │  (High Priority) │    │  (Normal Prio)   │      │
│  └────────┬─────────┘    └──────────────────┘    └────────┬─────────┘      │
│           │                                               │                │
│           │  Lock-free SPSC Ring Buffer (rtrb)            │                │
│           │                                               │                │
│           ▼                                               ▼                │
│  ┌──────────────────┐                            ┌──────────────────┐      │
│  │  PRE-ROLL        │                            │  DISK I/O        │      │
│  │  RING BUFFER     │                            │  (WAV/BW64)      │      │
│  │  (rtrb SPSC)     │                            │                  │      │
│  └──────────────────┘                            └──────────────────┘      │
│                                                                             │
│  ┌──────────────────┐                                                       │
│  │  UI METER/STATE  │  ← 60 fps, atomic snapshot reads only                │
│  │  BRIDGE          │                                                       │
│  │  (Tauri Event)   │                                                       │
│  └──────────────────┘                                                       │
└─────────────────────────────────────────────────────────────────────────────┘
```

### Thread Responsibilities

| Thread | Priority | Core Binding | Role |
|--------|----------|--------------|------|
| **RT Audio Callback** | `THREAD_PRIORITY_TIME_CRITICAL` (Windows) / `SCHED_FIFO` (Linux) | Dedicated core (configurable) | Pulls samples from backend, pushes to pre-roll ring, reads monitor mix, writes to output |
| **LTC Decode Thread** | High | Any | Consumes audio from ring, decodes SMPTE LTC, updates transport state atomics |
| **Storage Writer A** | Normal | Any | Consumes from ring, writes primary drive (interleaved WAV/BW64) |
| **Storage Writer B** | Normal | Any | Consumes from ring, writes mirror drive (redundant copy) |
| **UI Bridge** | Normal | Any | 60 Hz timer, reads atomic meter values, emits Tauri events to webview |

### Data Flow

```
AudioBackend ──▶ RT Callback ──▶ Pre-Roll Ring (rtrb Producer)
                                      │
                    ┌─────────────────┼─────────────────┐
                    ▼                 ▼                 ▼
              LTC Decoder      Storage Writer A   Storage Writer B
              (Consumer)       (Consumer)         (Consumer)
                    │
                    ▼
              Transport State (atomics)
                    │
                    ▼
              UI Bridge (60 Hz poll)
```

---

## 2. RAM Budget Math

### Formula

```
bytes_per_sample = 4  (32-bit float)
bytes_per_frame  = channels × bytes_per_sample
ring_bytes       = sample_rate × pre_roll_seconds × bytes_per_frame × 2 (safety factor)
```

### Default Configuration: 64ch × 48 kHz × 10s

```
bytes_per_frame  = 64 × 4 = 256 bytes
frames_per_sec   = 48,000
frames_10s       = 480,000
ring_bytes       = 480,000 × 256 × 2 = 245,760,000 bytes ≈ 234.4 MiB
```

| Component | Allocation | Size |
|-----------|-----------|------|
| Pre-roll ring buffer (rtrb) | 245,760,000 B | **234.4 MiB** |
| LTC decode scratch buffer | 4,096 B | 4 KiB |
| Writer A internal buffer | 1,048,576 B | 1 MiB |
| Writer B internal buffer | 1,048,576 B | 1 MiB |
| Monitor mix bus (64×2 float) | 512 B | 0.5 KiB |
| **Total** | | **≈ 236.4 MiB** |

### Maximum Configuration: 64ch × 192 kHz × 10s

```
bytes_per_frame  = 64 × 4 = 256 bytes
frames_per_sec   = 192,000
frames_10s       = 1,920,000
ring_bytes       = 1,920,000 × 256 × 2 = 983,040,000 bytes ≈ 937.5 MiB
```

| Component | Allocation | Size |
|-----------|-----------|------|
| Pre-roll ring buffer (rtrb) | 983,040,000 B | **937.5 MiB** |
| LTC decode scratch buffer | 4,096 B | 4 KiB |
| Writer A internal buffer | 4,194,304 B | 4 MiB |
| Writer B internal buffer | 4,194,304 B | 4 MiB |
| Monitor mix bus (64×2 float) | 512 B | 0.5 KiB |
| **Total** | | **≈ 945.5 MiB** |

### Notes

- The `× 2` safety factor accounts for rtrb's internal slot overhead and prevents producer starvation during disk I/O bursts.
- Ring buffer memory is allocated once at startup via `rtrb::RingBuffer::<f32>::new(capacity)` and never reallocated.
- All other allocations are fixed-size and pre-allocated during initialization.

---

## 3. Real-Time Callback Contract

### Guarantees

The RT audio callback **must never**:

| Forbidden Operation | Reason |
|---------------------|--------|
| Allocate heap memory (`Vec::push`, `Box::new`, `String`, `format!`) | Non-deterministic latency, page faults |
| Acquire any lock (`Mutex`, `RwLock`, `std::sync::Once`) | Priority inversion, unbounded blocking |
| Perform disk I/O (file read/write, `println!`, logging to file) | Unbounded latency |
| Call into the OS kernel (syscalls beyond audio driver) | Context switch, scheduling jitter |
| Use `std::sync::mpsc` or any blocking channel | Internal mutex + allocation |
| Call `sleep`, `yield_now`, or any blocking wait | Deadline miss |
| Panic or unwind across FFI boundary | Undefined behavior, driver crash |
| Call `Rc::clone` / `Arc::clone` (atomic refcount is OK) | Non-atomic refcount not thread-safe |

### Allowed Operations

- `rtrb::Producer::push()` / `rtrb::Consumer::pop()` — lock-free, wait-free, no allocation
- Atomic loads/stores (`AtomicU64`, `AtomicBool`, `AtomicF32` via `AtomicU32` bits)
- Stack-allocated arrays and fixed-size buffers
- Branchless DSP math (SIMD intrinsics, `std::arch`)
- `memcpy` / `memmove` on pre-allocated buffers
- Reading from pre-allocated lookup tables (sine tables, filter coefficients)

### Code Contract

```rust
/// The callback signature. All implementations MUST adhere to the
/// zero-alloc / zero-lock contract documented above.
pub trait AudioCallback: Send {
    /// Called by the audio backend on the RT thread.
    ///
    /// # Safety Contract
    /// - `input` and `output` are valid for the duration of this call.
    /// - This function must return within `frames / sample_rate` seconds.
    /// - No heap allocation, no locks, no I/O, no panics.
    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize);
}
```

### Enforcement

- The RT callback is compiled with `#![deny(unsafe_op_in_unsafe_fn)]` and runs under a custom allocator shim that aborts on any allocation attempt during debug builds.
- CI runs a `loom`-based model check and a `dhat` heap profiler to verify zero allocations across a 10-minute stress test.

---

## 4. AudioBackend Trait

```rust
/// Unified audio backend abstraction.
///
/// Implementations:
/// - `WasmAudioBackend` (default, Windows WASAPI shared/exclusive mode)
/// - `AsioAudioBackend` (optional, `--features asio`, Steinberg ASIO SDK)
/// - `VirtualAudioBackend` (test signal generator, headless Linux CI)
pub trait AudioBackend: Send {
    /// Human-readable backend name (e.g., "WASAPI", "ASIO", "Virtual").
    fn name(&self) -> &'static str;

    /// Enumerate available input/output devices.
    fn enumerate_devices(&self) -> Result<Vec<DeviceInfo>, BackendError>;

    /// Open a stream with the given configuration.
    ///
    /// Returns a boxed callback handle that is invoked on the RT thread.
    fn open_stream(
        &self,
        config: &StreamConfig,
        callback: Box<dyn AudioCallback>,
    ) -> Result<Box<dyn AudioStream>, BackendError>;

    /// Current input latency in frames (for UI display).
    fn input_latency_frames(&self) -> u32;

    /// Current output latency in frames (for UI display).
    fn output_latency_frames(&self) -> u32;

    /// Sample-accurate transport position (if supported by backend).
    fn transport_position(&self) -> Option<u64>;
}
```

### Backend Implementations

| Backend | Feature Flag | Platform | Notes |
|---------|-------------|----------|-------|
| **WASAPI** | *(default)* | Windows 10+ | Shared mode (default) or exclusive mode (lowest latency). Event-driven buffer switching. |
| **ASIO** | `--features asio` | Windows | Steinberg ASIO SDK 2.3. Requires ASIO driver. Bypasses Windows mixer. |
| **Virtual** | `--features virtual-backend` | All (CI) | Generates sine sweep, pink noise, or SMPTE LTC timecode. No hardware required. |

### Virtual Test Signal Generator

```rust
/// Deterministic test signal generator for headless CI and development.
pub enum VirtualSignal {
    /// 1 kHz sine wave at -20 dBFS.
    Sine { freq_hz: f32, amplitude: f32 },
    /// Pink noise (-3 dB/octave) at -20 dBFS RMS.
    PinkNoise { seed: u64 },
    /// SMPTE LTC timecode (25 fps or 30 fps drop/non-drop).
    Ltc { fps: LtcFrameRate, start_tc: Timecode },
    /// 20 Hz – 20 kHz logarithmic sweep (30 seconds).
    Sweep { duration_secs: f32 },
}
```

The virtual backend runs on a timer thread that synthesizes samples in blocks of 64 frames, simulating a real audio device. It is used in CI to validate:

- Ring buffer integrity under sustained load
- LTC decode accuracy (bit-exact comparison against reference decoder)
- Storage writer file format compliance (WAV header, BW64 metadata)
- Zero-allocation verification via `dhat`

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

## 6. Dual-ASIO Worker & DVS Headphone Monitoring Guardrails
- **3-Mode DVS Headphone Monitoring (Zero Risk to Recorded Audio):**
  1. **Local WASAPI Output (Laptop Jack / USB DAC):** Read-only downstream tap via lock-free ring buffer with micro-ASRC. Zero impact on DVS recorded samples even if the DAC glitches or disconnects.
  2. **DVS ASIO Output (Ch 1–2):** Bidirectional DVS output straight to console Cue return or Dante headphone amp (~2–4 ms, single clock domain).
  3. **Dual Simultaneous Output:** DVS Out + local WASAPI backup/director feed.
- **True Dual-ASIO (`rr-asio-worker`):** To bypass Windows' 1-ASIO-driver-per-process limit (e.g., 64ch DVS ASIO + 32ch USB Mixing Console ASIO simultaneously), spawn an isolated `rr-asio-worker` subprocess per secondary ASIO driver streaming planar `f32` audio over lock-free Windows named shared memory into `rr-daemon`.
- **Clock Sync & Phase-Coherence Guardrail:**
  - Hardware-clocked devices (Dante/Wordclock/AES) support **per-device static latency offset calibration** (samples) for sample-locked alignment.
  - Unsynced secondary devices use transparent `rubato` ASRC and MUST display an explicit amber **`UNSYNCED · ASRC ±ppm (Not Phase-Coherent)`** badge in the Patchbay so operators never mix phase-critical mics across unsynced clocks.

---

## 7. Mix-Bus-Only Conditioning & MIT-Clean ASIO Loading
- **Mix-Bus-Only Conditioning (ISOs Stay 100% Bit-Pure):** Optional per-channel **Polarity Flip (`Ø`)**, **80 Hz 2nd-order Butterworth HPF**, and **0–20 ms Delay Alignment** (to time-align Boom vs. digital wireless Lavs like Axient/A20) applied strictly on the internal software Mix L/R bus—zero processing on recorded ISO tracks.
- **MIT-Clean Windows ASIO:** Never commit proprietary Steinberg ASIO SDK headers into the repo; load installed ASIO drivers via clean-room Windows Registry COM (`HKLM\SOFTWARE\ASIO`) or optional build-time `ASIO_SDK_DIR`.
