```markdown
# Timecode and Auto-Roll in Resonate Recorder

This document describes the timecode decoding, generation, and auto-roll subsystems of Resonate Recorder. It covers SMPTE 12M Linear Timecode (LTC), MIDI Timecode (MTC), the internal Time-of-Day (ToD) clock, and the Auto-Roll state machine.

---

## 1. SMPTE 12M LTC Decoding

### 1.1 80-bit Frame Structure

An LTC frame consists of 80 bits transmitted serially at a rate determined by the nominal framerate. The bit layout is as follows:

| Bits | Field | Description |
|------|-------|-------------|
| 0–3  | Frame units | BCD 0–9 |
| 4–7  | Frame tens | BCD 0–2 (or 0–3 for 30 fps) |
| 8–9  | Drop-frame flag | `00` = NDF, `01` = DF (bit 10 is the LSB of the flag) |
| 10   | Color frame flag | Unused by Resonate Recorder |
| 11–15| User bits field 1 | Binary group 1 |
| 16–19| Seconds units | BCD 0–9 |
| 20–23| Seconds tens | BCD 0–5 |
| 24–25| Field mark / polarity | Bit 27 is the polarity correction bit |
| 26–31| User bits field 2 | Binary group 2 |
| 32–35| Minutes units | BCD 0–9 |
| 36–39| Minutes tens | BCD 0–5 |
| 40–42| Binary group flag | Bits 43, 58, 59 are flag bits |
| 43   | Binary group flag 0 | |
| 44–47| User bits field 3 | Binary group 3 |
| 48–51| Hours units | BCD 0–9 |
| 52–55| Hours tens | BCD 0–2 |
| 56–57| Binary group flag 1 | |
| 58   | Binary group flag 2 | |
| 59   | Binary group flag 3 | |
| 60–63| User bits field 4 | Binary group 4 |
| 64–79| Sync word | `0011 1111 1111 1101` (0x3FFD) |

The sync word is transmitted LSB-first: `1 0 1 1 1 1 1 1 1 1 1 1 1 1 0 0` (bit 64 = 1, bit 79 = 0).

### 1.2 Biphase-Mark (Manchester) Decoding

LTC uses biphase-mark encoding (a variant of Manchester). Each bit cell contains **one or two transitions**:

- **Logic 0**: One transition at the start of the bit cell.
- **Logic 1**: Two transitions — one at the start and one at the midpoint.

The decoder operates on a mono `f32` audio channel sampled at the project sample rate (typically 48 kHz). The state machine is as follows:

```
States: IDLE, SYNC_SEARCH, BIT_READ, FRAME_VALIDATE
```

#### IDLE
- Wait for a transition (zero-crossing) in the input signal.
- Measure the time since the last transition. If it is approximately one bit period (within ±15%), enter `SYNC_SEARCH`.

#### SYNC_SEARCH
- Accumulate bits into a shift register.
- After each bit, check if the last 16 bits match the sync word (`0x3FFD` or its complement `0xC002` for inverted polarity).
- On match, reset bit counter and enter `BIT_READ`.

#### BIT_READ
- For each of the 80 bit positions:
  - Sample the transition pattern.
  - If a transition occurs at the midpoint → bit = 1.
  - If no midpoint transition → bit = 0.
- After 80 bits, verify the sync word at positions 64–79.
- If valid, parse the frame fields and enter `FRAME_VALIDATE`.

#### FRAME_VALIDATE
- Check BCD ranges for frame, seconds, minutes, hours.
- Check drop-frame flag consistency.
- If valid, emit a `TimecodeFrame` event.

### 1.3 Polarity and Drift Tolerance

- **Polarity**: The decoder auto-detects signal polarity by checking both the sync word and its bitwise complement. Once polarity is locked, it is maintained until a sync loss.
- **Drift tolerance**: The bit period is continuously tracked using a phase-locked loop (PLL) with a time constant of ~200 ms. The decoder tolerates ±10% instantaneous bit-period deviation and ±5% long-term drift from the nominal framerate.
- **Jitter**: Input jitter up to ±2% of the bit period is absorbed by the PLL.

### 1.4 Supported Framerates

| Framerate | Nominal fps | Bit period @ 48 kHz (samples) | Drop-frame |
|-----------|-------------|-------------------------------|------------|
| 23.976    | 24000/1001  | 2002.0                         | No         |
| 24        | 24          | 2000.0                         | No         |
| 25        | 25          | 1920.0                         | No         |
| 29.97 DF  | 30000/1001  | 1601.6                         | Yes        |
| 29.97 NDF | 30000/1001  | 1601.6                         | No         |
| 30        | 30          | 1600.0                         | No         |

### 1.5 Drop-Frame Math

For 29.97 DF, two frame numbers are dropped at the start of every minute **except** every tenth minute.

```
total_minutes = hours * 60 + minutes
frames_to_drop = 2 * (total_minutes - total_minutes / 10)
```

To convert a frame count to a DF timecode:

1. Compute `total_frames = frames + frames_to_drop`.
2. Derive hours, minutes, seconds, frames from `total_frames` using nominal 30 fps division.
3. The resulting timecode is the **displayed** DF value.

To convert a DF timecode back to a raw frame count:

1. Compute `raw_frames` from the displayed timecode using nominal 30 fps.
2. Subtract `frames_to_drop`.

---

## 2. Time-of-Day (ToD) Free-Run Clock

When no external timecode source is present, Resonate Recorder uses an internal free-running clock for timestamping and auto-roll decisions.

### 2.1 Clock Source

- Based on `std::time::Instant` (monotonic) combined with a wall-clock offset captured at startup.
- The clock is initialized from the system's real-time clock (RTC) at process start.

### 2.2 Drift Compensation

The ToD clock is subject to drift relative to true wall-clock time due to:

- System clock slew (NTP adjustments)
- CPU frequency scaling
- Process scheduling delays

Drift compensation works as follows:

1. Every 10 seconds, the clock compares its elapsed time against `SystemTime::now()`.
2. The difference is fed into a first-order low-pass filter with a time constant of 60 seconds.
3. The filtered offset is applied as a gradual correction to the clock's rate (not a step change), ensuring monotonicity.
4. Maximum correction rate: ±500 ppm (parts per million).

This ensures that timestamps remain monotonic while tracking wall-clock time within ±1 ms under normal conditions.

---

## 3. MIDI Timecode (MTC) Parsing

MTC is received via MIDI input (USB or 5-pin DIN). Two message types are parsed:

### 3.1 Quarter-Frame Messages (F1)

Each quarter-frame message carries 2 bytes:

```
F1 <data>
```

The data byte encodes:

| Bits | Field |
|------|-------|
| 0–3  | Value (nibble) |
| 4–6  | Piece index (0–7) |
| 7    | Unused (0) |

Eight quarter-frame messages assemble a full timecode:

| Piece | Field |
|-------|-------|
| 0     | Frame units (low nibble) |
| 1     | Frame tens (low nibble) |
| 2     | Seconds units (low nibble) |
| 3     | Seconds tens (low nibble) |
| 4     | Minutes units (low nibble) |
| 5     | Minutes tens (low nibble) |
| 6     | Hours units (low nibble) |
| 7     | Hours tens + rate (high nibble) |

The rate nibble in piece 7:

| Value | Framerate |
|-------|-----------|
| 0     | 24 fps    |
| 1     | 25 fps    |
| 2     | 29.97 DF  |
| 3     | 30 fps    |

The parser validates piece ordering (0→7) and rejects out-of-order or duplicate pieces.

### 3.2 Full-Frame SysEx Messages

```
F0 7F <device_id> 01 01 <hr> <mn> <sc> <fr> F7
```

| Byte | Field |
|------|-------|
| `7F` | Universal SysEx (real-time) |
| `<device_id>` | 0x7F = all devices |
| `01 01` | MTC full-frame message |
| `<hr>` | Hours (0–23, bit 5–4 = rate) |
| `<mn>` | Minutes (0–59) |
| `<sc>` | Seconds (0–59) |
| `<fr>` | Frames (0–29) |

The rate bits in the hours byte:

| Bits 5–4 | Framerate |
|----------|-----------|
| 00       | 24 fps    |
| 01       | 25 fps    |
| 10       | 29.97 DF  |
| 11       | 30 fps    |

Full-frame messages reset the quarter-frame assembly state and provide an immediate timecode update.

---

## 4. Auto-Roll State Machine

The Auto-Roll feature automatically starts and stops recording based on timecode presence and continuity.

### 4.1 States

```
IDLE → TC_DETECTED → RECORDING → HOLD_OFF → STOPPED
  ↑                                      ↓
  └────────────── (timecode lost) ───────┘
```

| State | Description |
|-------|-------------|
| `IDLE` | No timecode detected. Waiting for input. |
| `TC_DETECTED` | Timecode present but not yet stable. Debouncing. |
| `RECORDING` | Timecode stable and recording active. |
| `HOLD_OFF` | Timecode lost or stopped. Waiting to confirm before stopping. |
| `STOPPED` | Recording stopped. Waiting for new timecode. |

### 4.2 Transitions

#### IDLE → TC_DETECTED
- Trigger: Any valid timecode frame received (LTC or MTC).
- Action: Start debounce timer (default **500 ms**).

#### TC_DETECTED → RECORDING
- Trigger: Debounce timer expires with continuous valid timecode (no gaps > 100 ms).
- Action: Start recording. Flush pre-roll buffer (see §4.3).

#### TC_DETECTED → IDLE
- Trigger: Debounce timer expires but timecode was intermittent.
- Action: Reset state.

#### RECORDING → HOLD_OFF
- Trigger: Timecode gap > 100 ms, or timecode stops advancing (freeze), or explicit stop command.
- Action: Start hold-off timer (default **2 s**).

#### HOLD_OFF → RECORDING
- Trigger: Valid timecode resumes before hold-off timer expires.
- Action: Continue recording seamlessly (no gap in output file).

#### HOLD_OFF → STOPPED
- Trigger: Hold-off timer expires without timecode recovery.
- Action: Stop recording. Finalize file.

#### STOPPED → TC_DETECTED
- Trigger: New valid timecode detected.
- Action: Start debounce timer.

### 4.3 Pre-Roll Flush Integration

Resonate Recorder maintains a circular pre-roll buffer of audio (default: 3 seconds). When transitioning from `TC_DETECTED` to `RECORDING`:

1. The pre-roll buffer is flushed to the output file **before** the current audio.
2. The flushed audio is timestamped such that the first sample aligns with the detected timecode frame.
3. If the pre-roll buffer contains less than the configured duration (e.g., at startup), only the available audio is flushed.

### 4.4 Manual Override Priority

Manual transport commands (Record, Stop, Pause) always take precedence over Auto-Roll:

| Manual Command | Effect |
|----------------|--------|
| **Record** | Immediately enters `RECORDING` regardless of Auto-Roll state. Auto-Roll is suspended until manual Stop. |
| **Stop** | Immediately enters `STOPPED`. Auto-Roll is suspended until manual Record or timecode re-acquisition. |
| **Pause** | Pauses recording but remains in `RECORDING` state. Auto-Roll timers are frozen. |

When manual override is active, Auto-Roll transitions are ignored until the user explicitly re-enables Auto-Roll mode.

### 4.5 In the desktop app

Switched on and off in the timecode panel (click the big timecode), also while rolling; it is kept
across restarts. Works in every timecode mode: the LTC input is the trigger, whatever the clock follows.

- **Only a start rolls.** Timecode that already runs when Auto-Roll is switched on, when the input is
  patched, when the program opens or after a STOP by hand is waited out (`AUTO-ROLL WAITS`). It has to
  stand still for 500 ms first. A frozen timecode counts as standing still.
- **Pre-roll** counts back from the first timecode frame, not from the moment the 500 ms are over.
  The `cue ` marker is on that frame, or one later: the very first one is sometimes needed to lock on.
- **A take begun by hand is only ended by hand.** STOP during an automatic take works as always.
- **A start that fails** (no drive, no armed track) puts a red banner up and is tried again every
  second for as long as the timecode runs.
- **When the interface drops out** the take goes on: nobody knows what the camera does.

---

## 5. Deterministic LTC Audio Synthesizer

For headless Linux unit tests, Resonate Recorder includes a deterministic LTC audio synthesizer. It generates LTC-encoded audio frames in memory without requiring audio hardware.

### 5.1 Design

- Pure Rust implementation, no external dependencies.
- Generates `f32` samples at any sample rate (default 48 kHz).
- Deterministic: given the same timecode and seed, output is bit-identical.
- Supports all six framerates listed in §1.4.

### 5.2 Usage

```rust
use resonate_recorder::ltc_synth::LtcSynth;

let mut synth = LtcSynth::new(48_000, Framerate::Fps29_97_DF);
let samples: Vec<f32> = synth.render_frame(Timecode::new(1, 2, 3, 4), 0.5);
```

### 5.3 Implementation Notes

- Each bit cell is rendered as a series of linear ramps between -1.0 and +1.0 to approximate a square wave with finite slew rate (default: 10 samples per transition).
- The sync word is always transmitted with correct polarity.
- User bits default to `0x00 0x00 0x00 0x00`.
- The synthesizer includes a `--selftest` mode that decodes its own output and verifies round-trip integrity.

### 5.4 Test Coverage

The synthesizer is used in the following unit tests:

- **Round-trip decode**: Encode → decode → compare timecode.
- **Drop-frame math**: Verify DF frame counts at minute boundaries.
- **Polarity inversion**: Decode inverted signal and verify polarity detection.
- **Drift tolerance**: Decode signal with ±5% bit-period deviation.
- **Auto-Roll integration**: Feed synthesized LTC into the Auto-Roll state machine and verify transitions.

---

*End of document.*

---

## 6. Midnight Rollover & Exact `1000/1001` Pull-Down Math (Mandatory Unit Tests)
- **Midnight Wrap-Around (`23:59:59:FF -> 00:00:00:00`):** Auto-Roll and TC Drift MUST treat `23:59:59 -> 00:00:00` as forward `+1` frame progression (never a negative 24-hour jump). BEXT `TimeReference` stays anchored at the take start sample count since midnight.
- **Exact Integer Pull-Down Ratios:** For `23.976` (`24000/1001`) and `29.97` (`30000/1001`), compute `TimeReference` and frame durations using exact rational/u128 integer arithmetic (`48000 * 1001 / 24000 = 2002` samples/frame at 48 kHz) — zero floating-point drift over 12-hour rolls.

---

## 7. Desktop Master Clock, Timecode Panel and User Bits

Code: `apps/desktop/src-tauri/src/tc_engine.rs` (clock), `tc_settings.rs` (saved settings, user bits), `tc_commands.rs` (commands and engine glue), `ltc_out.rs` (LTC OUT). UI: `components/timecode/`, opened from the big timecode readout.

One clock feeds the display, the WAV TimeReference and LTC OUT. It counts captured samples while an interface is open and uses the OS clock only across a gap (interface reopened, unplugged or stalled).

| Mode | Behaviour |
|------|-----------|
| Follow LTC (default) | Follows the LTC input. On loss it keeps counting from the last good frame (Q7). Time of day is used only if LTC was never seen. |
| Jam Once | Takes one good LTC frame, then ignores the input. A pending jam waits until the take is cut. |
| Time of Day | Set from the computer clock when the app opens, when the mode is picked and when the frame rate changes, then runs on. At 23.976 and 29.97 NDF it falls 3.6 s an hour behind the clock, as on any recorder. |
| Free Run | Runs from the TC the operator set. |
| Rec Run | Advances only by recorded audio; the next take starts on the next whole frame. Always-Record and rescue files keep time of day. |

- An LTC frame counts only if it follows on from the frame before it, so a garbled frame cannot move the clock.
- Mode, TC and user bits are locked while recording.
- The clock is saved every 30 s and on each change. After a restart, Free Run carries on from the computer clock, so it is close but not frame accurate. A held LTC clock comes back as `RE-JAM`, and only if it is under 12 hours old.
- LTC lost during a take adds `LTC FREE-RUN` to the take notes and sets the Sound Report flag.
- A timecode day at 23.976 and 29.97 NDF is 86,486.4 s of real time. All wrapping uses `tc_day_samples`, never 86,400 s.

**User bits.** Sources: Auto (copy from LTC, else shoot date), Date (`MMDDYY`, `DDMMYY` or `YYMMDD` plus two free digits), Roll, or Custom. They go to iXML `UBITS`, LTC OUT, the CSV report (per take) and the PDF header. The first digit shown is binary group 8 and the last is group 1, matching libltc.

**LTC OUT** is steered inside the output callback, including the reported output latency. Speed is trimmed by at most 0.2 %; a change of the timecode itself restarts the generator on the next frame edge. With no such change, an error over half a frame must last 12 frames first, because sound cards briefly report a wrong latency when another program opens them. Capture block times are smoothed for the same reason (`block_clock.rs`): late, bunched blocks must not move LTC OUT. Input converter delay is not compensated.
