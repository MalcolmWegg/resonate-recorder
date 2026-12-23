# BWF / iXML Specification for Resonate Recorder

## 1. WAV Container Layout

### 1.1 RIFF/WAVE Base Structure

All files begin with a standard RIFF header. For files expected to exceed 4 GiB, the container is RF64 from inception (never converted mid-recording).

```
Offset  Size  Field           Value
------  ----  -----           -----
0x00    4     ChunkID         "RIFF" (or "RF64" for RF64)
0x04    4     ChunkSize       (file size - 8) or 0xFFFFFFFF for RF64
0x08    4     Format          "WAVE"
```

### 1.2 RF64 ds64 Chunk (RF64 only)

Present immediately after the RIFF header when the file is RF64. Written at file creation with final values patched on close.

```
Offset  Size  Field           Value
------  ----  -----           -----
0x0C    4     ChunkID         "ds64"
0x10    4     ChunkSize       28 (0x1C)
0x14    8     RiffSize64      Final RIFF size (uint64 LE)
0x1C    8     DataSize64      Final data chunk size (uint64 LE)
0x24    8     SampleCount64   Total samples per channel (uint64 LE)
0x2C    4     TableLength     Number of table entries (0)
```

### 1.3 JUNK Placeholder Chunk

A fixed-size JUNK chunk is always written after `ds64` (RF64) or after the RIFF header (standard WAV), before `fmt `. Size is configurable; default **4096 bytes**. This reserves space for in-place metadata growth without rewriting audio data.

```
Offset  Size  Field           Value
------  ----  -----           -----
0x00    4     ChunkID         "JUNK"
0x04    4     ChunkSize       4096 (default)
0x08    4096  Data            Zero-filled; overwritten during re-tagging
```

### 1.4 fmt Chunk (WAVE_FORMAT_EXTENSIBLE)

Always uses `WAVE_FORMAT_EXTENSIBLE` (format code `0xFFFE`) for all channel counts and bit depths.

```
Offset  Size  Field               Value
------  ----  -----               -----
0x00    4     ChunkID             "fmt "
0x04    4     ChunkSize           40 (0x28)
0x08    2     wFormatTag          0xFFFE (WAVE_FORMAT_EXTENSIBLE)
0x0A    2     nChannels           1–64
0x0C    4     nSamplesPerSec     Sample rate (e.g., 48000, 96000, 192000)
0x10    4     nAvgBytesPerSec    nSamplesPerSec * nBlockAlign
0x14    2     nBlockAlign        nChannels * (wBitsPerSample / 8)
0x16    2     wBitsPerSample     16, 24, or 32
0x18    2     cbSize             22
0x1A    2     wValidBitsPerSample 16, 24, or 32 (matches wBitsPerSample)
0x1C    4     dwChannelMask      Per-channel assignment (see 1.5)
0x20    16    SubFormat          GUID (see 1.6)
```

### 1.5 Channel Mask

| Channel Count | Mask (hex) | Layout |
|---------------|------------|--------|
| 1 (Mono)      | `0x00000004` | FC (front center) |
| 2             | `0x00000003` | FL, FR |
| 4             | `0x00000033` | FL, FR, BL, BR |
| 6             | `0x0000003F` | FL, FR, FC, LFE, BL, BR |
| 8             | `0x0000063F` | FL, FR, FC, LFE, BL, BR, SL, SR |
| 16            | `0x0000FFFF` | First 16 standard channels |
| 32            | `0xFFFFFFFF` | All 32 standard channels |
| 64            | `0xFFFFFFFF` | All 32 standard + 32 custom (mask saturated) |

For channel counts not listed above, the mask uses the lowest N bits of the standard channel ordering. For counts > 32, the mask is `0xFFFFFFFF` and channel identity is conveyed exclusively via iXML `TRACK_LIST`.

### 1.6 SubFormat GUIDs

| Bit Depth | GUID |
|-----------|------|
| 16-bit PCM | `00000001-0000-0010-8000-00AA00389B71` (KSDATAFORMAT_SUBTYPE_PCM) |
| 24-bit PCM | `00000001-0000-0010-8000-00AA00389B71` (KSDATAFORMAT_SUBTYPE_PCM) |
| 32-bit float | `00000003-0000-0010-8000-00AA00389B71` (KSDATAFORMAT_SUBTYPE_IEEE_FLOAT) |

### 1.7 data Chunk

```
Offset  Size  Field           Value
------  ----  -----           -----
0x00    4     ChunkID         "data"
0x04    4     ChunkSize       (RF64: 0xFFFFFFFF; actual size in ds64)
0x08    N     AudioData       Interleaved samples, little-endian
```

**Sample formats:**
- **16-bit**: Signed integer, two's complement, range [-32768, 32767]
- **24-bit**: Signed integer, two's complement, packed in 3 bytes (no padding byte), range [-8388608, 8388607]
- **32-bit float**: IEEE 754 single-precision, range [-1.0, +1.0]

### 1.8 Chunk Ordering (Final File)

```
RIFF/RF64 header
├── ds64          (RF64 only)
├── JUNK          (4096 bytes default, zero-filled)
├── fmt           (WAVE_FORMAT_EXTENSIBLE, 40-byte body)
├── bext          (EBU Tech 3285 v2, see §2)
├── iXML          (iXML 2.10, see §3)
├── data          (audio payload)
└── (optional)    Other chunks (cue, LIST/INFO, etc.)
```

---

## 2. EBU Tech 3285 BEXT v2 Chunk

### 2.1 Fixed-Length Header (602 bytes)

```
Offset  Size  Field            Description
------  ----  -----            -----------
0x00    4     ChunkID          "bext"
0x04    4     ChunkSize        ≥ 602 (0x25A)
0x08    256   Description      Free-form ASCII, null-padded
0x108   32    Originator       "RESONATE RECORDER" (null-padded)
0x128   32    OriginatorRef    Unique device ID (null-padded)
0x148   10    OriginationDate  "YYYY-MM-DD" (UTC)
0x152   8     OriginationTime  "HH:MM:SS" (UTC)
0x15A   8     TimeReferenceLow  Sample count since midnight (uint64 LE)
0x162   8     TimeReferenceHigh (upper 32 bits; zero for < 2^32 samples)
0x16A   2     Version          BWF version = 0x0002
0x16C   64    UMID             SMPTE UMID (zero-filled if unused)
0x1AC   190   Reserved         Zero-filled
0x26A   0     CodingHistory    Variable-length, CRLF-terminated (see 2.2)
```

### 2.2 TimeReference Calculation

`TimeReference` is the absolute sample count since local midnight at the moment the first sample of the file was captured:

```
TimeReference = (hours * 3600 + minutes * 60 + seconds) * sampleRate
              + floor(fractional_seconds * sampleRate)
```

The value is stored as a 64-bit little-endian integer split across `TimeReferenceLow` (offset 0x15A) and `TimeReferenceHigh` (offset 0x162). For sample rates up to 384 kHz, the low 32 bits cover ~3.1 hours; the high field handles the remainder.

### 2.3 CodingHistory Format

Variable-length ASCII string appended after the 602-byte fixed header. Each line is terminated with CRLF (`\r\n`). Lines are appended chronologically.

**Line format:**

```
A=<ANALOG|PCM|MPEG|FLOAT>,F=<sample_rate>,W=<bit_depth>,M=<MONO|STEREO|MULTI>,T=<recorder_id>,<YYYY-MM-DD>,<HH:MM:SS>,<counter>,<timezone>
```

**Example:**

```
A=PCM,F=48000,W=24,M=MULTI,T=RESONATE-0001,2025-01-15,14:32:07,0001,+0000
A=FLOAT,F=96000,W=32,M=STEREO,T=RESONATE-0001,2025-01-15,14:32:07,0001,+0000
```

**Rules:**
- `A=FLOAT` is used for 32-bit float recordings; `A=PCM` for 16/24-bit integer.
- `W` reflects the container bit depth (16, 24, or 32).
- `M=MULTI` for channel count > 2; `M=STEREO` for 2 channels; `M=MONO` for 1 channel.
- The counter is a monotonically increasing per-device recording index (4 digits, zero-padded).
- Timezone is UTC offset as `+HHMM` or `-HHMM`.

---

## 3. iXML 2.10 Schema

### 3.1 Document Structure

The iXML chunk is stored as a UTF-8 XML document. The chunk header is:

```
Offset  Size  Field           Value
------  ----  -----           -----
0x00    4     ChunkID         "iXML"
0x04    4     ChunkSize       Length of XML payload in bytes
0x08    N     XMLPayload      UTF-8 XML document (no BOM)
```

### 3.2 Full XML Template

```xml
<?xml version="1.0" encoding="UTF-8"?>
<BWFXML xmlns="http://www.ixml.info/ns/ixml/2.10"
        xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"
        xsi:schemaLocation="http://www.ixml.info/ns/ixml/2.10 ixml_2.10.xsd">
  <PROJECT>PROJECT_NAME</PROJECT>
  <SCENE>SCENE_NAME</SCENE>
  <TAKE>001</TAKE>
  <TAPE>ROLL_NAME</TAPE>
  <CIRCLED>FALSE</CIRCLED>
  <WILD_TRACK>FALSE</WILD_TRACK>
  <FALSE_TAKE>FALSE</FALSE_TAKE>
  <NOTE></NOTE>
  <FILE_UID>550e8400-e29b-41d4-a716-446655440000</FILE_UID>
  <UBITS>00 00 00 00</UBITS>
  <SPEED>
    <TIMECODE_RATE>24/1</TIMECODE_RATE>
    <SAMPLE_RATE>48000</SAMPLE_RATE>
  </SPEED>
  <TRACK_LIST>
    <TRACK>
      <CHANNEL_INDEX>1</CHANNEL_INDEX>
      <INTERLEAVE_INDEX>1</INTERLEAVE_INDEX>
      <NAME>Mix L</NAME>
      <FUNCTION>MIX</FUNCTION>
    </TRACK>
    <TRACK>
      <CHANNEL_INDEX>2</CHANNEL_INDEX>
      <INTERLEAVE_INDEX>2</INTERLEAVE_INDEX>
      <NAME>Mix R</NAME>
      <FUNCTION>MIX</FUNCTION>
    </TRACK>
    <TRACK>
      <CHANNEL_INDEX>3</CHANNEL_INDEX>
      <INTERLEAVE_INDEX>3</INTERLEAVE_INDEX>
      <NAME>Boom</NAME>
      <FUNCTION>ISO</FUNCTION>
    </TRACK>
    <!-- Additional TRACK elements up to 64 total -->
  </TRACK_LIST>
</BWFXML>
```

### 3.3 Element Definitions

| Element | Type | Required | Description |
|---------|------|----------|-------------|
| `PROJECT` | string (max 255) | Yes | Project name from template |
| `SCENE` | string (max 255) | Yes | Scene/slate identifier |
| `TAKE` | string (max 255) | Yes | Take number, zero-padded (e.g., "001") |
| `TAPE` | string (max 255) | Yes | Roll/tape identifier |
| `CIRCLED` | boolean (`TRUE`/`FALSE`) | Yes | Circled take marker |
| `WILD_TRACK` | boolean | Yes | Wild track (no sync) marker |
| `FALSE_TAKE` | boolean | Yes | False take marker (see §5) |
| `NOTE` | string (max 2048) | No | Free-form notes |
| `FILE_UID` | UUID (RFC 4122) | Yes | Unique file identifier |
| `UBITS` | string "HH MM SS FF" | No | User bits from timecode |
| `SPEED/TIMECODE_RATE` | rational string | Yes | e.g., "24/1", "24000/1001", "25/1", "30/1" |
| `SPEED/SAMPLE_RATE` | integer | Yes | Audio sample rate in Hz |
| `TRACK_LIST/TRACK` | complex | Yes | One per audio channel (1–64) |
| `TRACK/CHANNEL_INDEX` | integer (1-based) | Yes | Logical channel number |
| `TRACK/INTERLEAVE_INDEX` | integer (1-based) | Yes | Position in interleaved data |
| `TRACK/NAME` | string (max 255) | Yes | Human-readable track name |
| `TRACK/FUNCTION` | enum | Yes | `MIX` or `ISO` |

### 3.4 TRACK_LIST Rules

- Exactly one `TRACK` element per audio channel (1–64).
- `CHANNEL_INDEX` and `INTERLEAVE_INDEX` are identical for standard interleaved files.
- `FUNCTION` is `MIX` for mixdown tracks, `ISO` for isolated/source tracks.
- Track names are user-configurable; defaults follow the pattern:
  - Mono: `Mix`
  - Stereo: `Mix L`, `Mix R`
  - Poly: `Mix L`, `Mix R`, `Boom`, `Lav 1`, `Lav 2`, `Plant L`, `Plant R`, etc.

### 3.5 Monophonic File Naming

For monophonic recordings, each channel is written to a separate file. The file naming convention appends a track suffix to the base name:

```
{PROJECT}/{ROLL}/{SCENE}_{TAKE}_T{NN}.WAV
```

Where `NN` is the zero-padded channel index (01–64). Each monophonic file contains:
- 1 channel in the `data` chunk
- `nChannels = 1` in `fmt `
- A `TRACK_LIST` with a single `TRACK` element whose `CHANNEL_INDEX` and `INTERLEAVE_INDEX` are both `1`, but whose `NAME` and `FUNCTION` reflect the original channel identity (e.g., `NAME="Boom"`, `FUNCTION="ISO"`).
- Identical `FILE_UID` across all files of the same take, with a per-file suffix in the UUID (last 4 hex digits encode the track index).

---

## 4. Crash-Safe Metadata Handling

### 4.1 Periodic Header Flushing

During recording, the file header (RIFF/ds64/JUNK/fmt/bext/iXML) is written at file creation and then **re-flushed every 5 seconds** (configurable, default `flush_interval_secs = 5`).

**Flush procedure:**

1. Buffer all pending audio samples in memory (bounded by flush interval).
2. Seek to offset 0.
3. Write the complete header block (RIFF/ds64/JUNK/fmt/bext/iXML) with current values:
   - `ds64.SampleCount64` = samples written so far
   - `ds64.DataSize64` = bytes written so far
   - `bext.TimeReference` = unchanged (set at recording start)
   - `bext.CodingHistory` = unchanged (set at recording start)
4. Seek to end of `data` chunk.
5. Write buffered audio samples.
6. Call `fsync()` on the file descriptor.

**Crash recovery:** On startup, Resonate Recorder scans for files with a `.resonate-tmp` extension or files whose `ds64.SampleCount64` does not match the actual `data` chunk size. Such files are repaired by:
- Truncating `data` to the last complete frame boundary.
- Patching `ds64` and RIFF sizes.
- Appending a `CodingHistory` line: `A=PCM,F=...,W=...,M=...,T=...,<date>,<time>,<counter>,+0000,CRASH_RECOVERY`

### 4.2 Atomic In-Place Metadata Re-tagging

Metadata updates (e.g., marking a false take, adding notes, changing scene) are performed **in place** without rewriting audio data.

**Procedure:**

1. Serialize the new iXML document and bext chunk to memory.
2. Verify the combined size of all metadata chunks (bext + iXML + any others) fits within the reserved JUNK space (4096 bytes default). If not, expand the JUNK reservation at file creation time (configurable `junk_size_bytes`).
3. Open the file in read/write mode.
4. Write the new bext chunk at its existing offset (immediately after `fmt `).
5. Write the new iXML chunk at its existing offset (immediately after bext).
6. If the new metadata is smaller than the old, zero-fill the remaining space within the JUNK chunk.
7. Update the JUNK chunk size field to reflect the new free space.
8. Call `fsync()`.

**Atomicity guarantee:** The write is performed as a single `pwrite()` syscall for each chunk (bext, then iXML). If a crash occurs between the two writes, the file remains parseable because:
- The bext chunk has a fixed-size header (602 bytes) plus a variable CodingHistory; the chunk size field is written first.
- The iXML chunk is self-delimiting via its chunk size field.
- A reader encountering a partially-written iXML chunk will fail XML validation but can still parse all audio data and the bext chunk.

**Audio byte preservation:** The `data` chunk is never modified during re-tagging. Audio bytes remain bit-for-bit identical. This is verified by computing and comparing SHA-256 hashes of the `data` chunk payload before and after re-tagging.

---

## 5. False Take Workflow

### 5.1 Trigger

A false take is triggered by the operator (hardware button, software command, or timecode event). The workflow is:

1. **Stop recording** (if still in progress).
2. **Tag the file** with `FALSE_TAKE=TRUE` in iXML (in-place, per §4.2).
3. **Append CodingHistory line**: `A=PCM,F=...,W=...,M=...,T=...,<date>,<time>,<counter>,+0000,FALSE_TAKE`
4. **Move the file** to the `FalseTakes/` subfolder within the current Roll directory (e.g., `{PROJECT}/{ROLL}/FalseTakes/{SCENE}_{TAKE}_FALSE.WAV`, mirrored on both Primary and Backup drives). *The desktop app does not do steps 3 and 4 yet (Q-20261223-03).*
5. **Decrement the Take counter** back by 1 (minimum `1`) so the next valid roll reuses the intended Take number.

### 5.2 Default Path & Filename Template

- Default template: `{PROJECT}/{ROLL}/{SCENE}_{TAKE}.WAV` (e.g., `MyFilm/S001/12A_T03.WAV`).
- Monophonic ISO mode appends `_T{CH:02}` (e.g., `MyFilm/S001/12A_T03_T01.WAV`).
- Collision detection automatically appends `_01`, `_02`, etc. — existing takes are never overwritten.

---

## 6. External Verification Contract (CT 111)

Every `rr-bwf` integration test suite MUST validate generated files against external third-party tools installed in CT 111 (not just our own parser):

- **`mediainfo --Output=XML <file.wav>`**: Verify channel count, sample rate, bit depth, BEXT `TimeReference`, `OriginationDate`, `OriginationTime`, and iXML `SCENE` / `TAKE` / `TAPE` / `CIRCLED` / `TRACK_LIST` fields.
- **`ffprobe -v error -show_format -show_streams <file.wav>`**: Verify valid RIFF/RF64 container, exact frame count, and decodable PCM stream for 16-bit, 24-bit, and 32-bit float Poly & Mono outputs.
- **In-place re-tag check**: SHA-256 of the raw `data` chunk payload MUST be bit-for-bit identical before and after re-tagging.

---

## 7. Windows Filename Sanitization, Extended Paths & Audit Trail
- **Strict Sanitizer:** Automatically replace Windows-illegal characters (`: / \ ? * " < > |`) and reserved names (`CON`, `PRN`, `AUX`, `NUL`, `COM1..9`, `LPT1..9`) with `_` before file creation so odd Scene/Project text can never block a live roll.
- **Extended Paths:** Prefix absolute Windows paths with `\\?\` when approaching `MAX_PATH` (`260` chars).
- **Immutable Audit Log (`audit.jsonl`):** Append-only JSONL log inside both Primary & Backup project folders recording every Roll, Stop, False Take, Metadata Re-Tag, Driver Reset, and Drive Disconnect with ISO-8601 UTC + Timecode.
