```markdown
# Resonate Recorder — UI Wireframes & Visual Specification

**Version:** 1.0
**Status:** Draft for Engineering Review
**Stack:** Tauri v2, React 18, TypeScript, Tailwind CSS
**License:** MIT

---

## 1. Visual Design Language

### 1.1 Core Philosophy
Resonate Recorder is a professional location sound tool. The UI must reject the "generic SaaS" aesthetic (soft shadows, rounded corners, pastel gradients, excessive whitespace). Instead, it adopts the visual language of high-end hardware carts (Sound Devices Scorpio, Aaton Cantar, Zaxcom Nova) and legacy software (Boom Recorder, Metacorder).

**Key Principles:**
- **High Contrast:** Pure black backgrounds, crisp 1px borders, no ambient occlusion or drop shadows.
- **Dense Information:** Data is packed tightly but legibly. No "card" layouts with padding for aesthetics.
- **Hardware Feel:** Buttons look like physical keys (beveled edges, active states), meters look like LED ladders.
- **Daylight Readable:** Optimized for outdoor use on high-nit screens. No reliance on subtle color differences.

### 1.2 Color Tokens (Tailwind Config)

```css
:root {
  /* Base Surfaces */
  --color-bg-base: #0A0A0A;        /* Main app background */
  --color-bg-panel: #111111;       /* Panel / section background */
  --color-bg-inset: #1A1A1A;       /* Inset wells, text inputs */
  --color-bg-raised: #222222;      /* Raised buttons, active elements */

  /* Borders & Dividers */
  --color-border-hard: #3A3A3A;    /* 1px structural borders */
  --color-border-soft: #2A2A2A;    /* Subtle dividers */
  --color-border-active: #00E5FF;  /* Focus ring / selected item */

  /* Typography */
  --color-text-primary: #F2F2F2;   /* Main text, labels */
  --color-text-secondary: #B3B3B3; /* Secondary info, units */
  --color-text-muted: #666666;     /* Disabled, placeholder */
  --color-text-inverse: #0A0A0A;   /* Text on bright backgrounds */

  /* Status & Metering */
  --color-rec: #FF2A2A;            /* Recording, clip indicator */
  --color-rec-dim: #7A1515;        /* Standby record */
  --color-warn: #FFB000;           /* Warning zone (-12 to -3 dBFS) */
  --color-ok: #00C853;             /* Safe zone (< -12 dBFS) */
  --color-peak-hold: #FFFFFF;      /* Peak hold line */
  --color-rms: #00E5FF;            /* RMS overlay bar */

  /* Accent / Interactive */
  --color-accent: #FF6D00;         /* Primary action (Record, Apply) */
  --color-accent-hover: #FF8A33;
  --color-info: #00B0FF;           /* Info, links */
  --color-false-take: #FF3D00;     /* Destructive / False Take */
  --color-wild-track: #AA00FF;     /* Wild Track */
  --color-circle: #00C853;         /* Circle Take */
}
```

### 1.3 Typography

- **Primary Font:** `"IBM Plex Mono", "JetBrains Mono", "Fira Code", monospace`
  - All numeric readouts (timecode, meters, track numbers, scene/take).
  - Tabular figures (`font-variant-numeric: tabular-nums`) for stable alignment.
- **Secondary Font:** `"Inter", "Roboto", system-ui, sans-serif`
  - UI labels, buttons, metadata fields, settings.
- **Sizing:**
  - **Timecode (Main):** `48px` / `64px` (user selectable), weight `700`, letter-spacing `-0.02em`.
  - **Track Labels:** `12px`, weight `600`, uppercase, letter-spacing `0.05em`.
  - **Meter Scale:** `10px`, weight `400`, color `--color-text-muted`.
  - **Button Text:** `14px`, weight `600`, uppercase, letter-spacing `0.08em`.
  - **Metadata Fields:** `14px`, weight `400`.

### 1.4 Component Styling

- **Buttons:** Flat rectangles with 1px `--color-border-hard` border. Active state: 1px `--color-border-active` border + `--color-bg-raised` background. Pressed state: inset shadow (simulating physical press). No border-radius (or max `2px`).
- **Panels:** `--color-bg-panel` background, 1px `--color-border-hard` border, no shadow.
- **Inputs:** `--color-bg-inset` background, 1px `--color-border-soft` border, focus border `--color-border-active`.
- **Scrollbars:** Custom thin scrollbars (8px), `--color-bg-inset` track, `--color-border-hard` thumb.

---

## 2. Meter Ballistics Specification

### 2.1 Rendering
- **Technology:** HTML5 Canvas (single canvas per meter bank, or one large canvas for all 64 channels to minimize DOM nodes).
- **Frame Rate:** 60fps target. Use `requestAnimationFrame` loop. Audio data is pushed from the backend (Rust) via Tauri events at a high rate (e.g., every 16ms) into a ring buffer. The render loop interpolates between buffer values for smooth 60fps motion.
- **Channel Count:** Up to 64 channels. Layout: horizontal meter bars (LED ladder style) or vertical bars (user toggle). Default: horizontal bars in a track strip table.

### 2.2 Meter Scale & Zones

- **Reference Level:** `-20 dBFS` (marked with a distinct tick and label "REF").
- **Scale Range:** `-60 dBFS` to `0 dBFS`. Tick marks at `-60, -50, -40, -30, -20, -12, -6, -3, 0`.
- **Color Zones:**
  - **Green:** `-60 dBFS` to `-12 dBFS` (exclusive). Color: `--color-ok`.
  - **Yellow:** `-12 dBFS` to `-3 dBFS` (exclusive). Color: `--color-warn`.
  - **Red:** `-3 dBFS` to `0 dBFS`. Color: `--color-rec`.
- **Clip Threshold:** `> -0.5 dBFS` (i.e., -0.4 dBFS and above). Triggers clip latch.

### 2.3 Meter Elements (per channel)

1.  **Background Track:** `--color-bg-inset` with subtle 1px grid lines at each tick mark.
2.  **Peak Bar (Instantaneous):** Solid fill from `-60 dBFS` up to current peak level. Color determined by zone.
3.  **RMS Overlay:** A thinner bar (or a distinct line) overlaid on the peak bar. Color: `--color-rms`. Represents short-term RMS (e.g., 300ms window).
4.  **Peak Hold Line:** A 2px horizontal line at the highest peak level reached in the last **2 seconds**. Color: `--color-peak-hold`. After 2 seconds, the line drops to the current peak level.
5.  **Clip Indicator:** A small square at the top (or right) of the meter. When clip is latched, it fills solid `--color-rec` and blinks (1s interval) until cleared.
6.  **Channel Label:** Below or above the meter. Format: `01`, `02`, ... `64` or user-defined track name (e.g., `BOOM L`). Color: `--color-text-secondary`.

### 2.4 Clip Latch Behavior

- **Trigger:** Any sample `> -0.5 dBFS`.
- **Visual:** Red square illuminates and blinks. The meter bar segment above `-0.5 dBFS` also stays red.
- **Clear Methods:**
  - Click on the clip indicator (mouse/touch).
  - Global hotkey: `Alt+C` (clear all clips).
  - Per-channel hotkey: `Ctrl+Alt+<channel_number>` (e.g., `Ctrl+Alt+1` for channel 1).
- **Persistence:** Clip latch state is stored per-channel and persists until manually cleared or a new recording starts (configurable: clear on new take).

### 2.5 Performance Notes

- Use `OffscreenCanvas` if available for background rendering.
- Batch all meter drawing operations per frame.
- Avoid React state updates for meter values; use refs and direct canvas manipulation.
- For 64 channels, consider rendering meters in chunks or using a single canvas with `drawImage` from pre-rendered gradient strips.

---

## 3. Screen Layouts

### 3.1 Main Cart View (Primary Recording Screen)

**Layout:** Full-screen, no scrolling. Designed for glanceability during takes.

```
+---------------------------------------------------------------------------------------------------+
| [REC ●] [PRE-ROLL 5s]  TC: 01:23:45:12   |  SCENE: 42A  TAKE: 07  ROLL: 003  |  [FALSE] [WILD] [CIRCLE] |
|                                          |  (Auto-increment bar)             |                         |
+------------------------------------------+-----------------------------------+-------------------------+
| TRACK STRIP TABLE (64ch)                                                                          |
| Ch | Label    | Meter (Horizontal)                                          | Clip | Gain | Pan |   |
|----|----------|-------------------------------------------------------------|------|------|-----|---|
| 01 | BOOM L   | [====|====|====|====|====|====|====|====|====|====|====|====] |  [X] | -12  | C   |   |
| 02 | BOOM R   | [====|====|====|====|====|====|====|====|====|====|====|====] |  [ ] | -12  | C   |   |
| 03 | LAV 1    | [====|====|====|====|====|====|====|====|====|====|====|====] |  [ ] | -6   | C   |   |
| ...| ...      | ...                                                         | ...  | ...  | ... |   |
| 64 | MIX L    | [====|====|====|====|====|====|====|====|====|====|====|====] |  [ ] | 0    | C   |   |
+---------------------------------------------------------------------------------------------------+
| STATUS BAR: 44.1kHz / 24-bit | 64ch | Drive A: 1.2TB free | Drive B: 1.2TB free | MIDI: OK | OSC: OK |
+---------------------------------------------------------------------------------------------------+
```

**Components:**
- **Top Left — Transport:**
  - Oversized `REC` button (red when armed, solid red + blinking when recording).
  - `PRE-ROLL` indicator (e.g., `5s`). Flashes yellow during pre-roll.
  - **Timecode Display:** `48px` or `64px` monospace. Shows current TC (LTC or internal). Color: `--color-text-primary`. Flashes red during recording.
- **Top Center — Scene/Take/Roll:**
  - Three fields: `SCENE`, `TAKE`, `ROLL`.
  - **Auto-increment:** After each take (or on `Circle`), `TAKE` increments. `ROLL` increments on new recording. `SCENE` is manual or auto from script.
  - Fields are editable inline (click to type).
- **Top Right — Take Actions:**
  - Three large buttons: `FALSE TAKE` (red), `WILD TRACK` (purple), `CIRCLE` (green).
  - One-tap: marks metadata, stops recording (if active), and advances to next take.
- **Center — Track Strip Table:**
  - Scrollable vertically if > ~16 channels visible (but 64ch should fit on 1080p with compact rows).
  - Columns: `Ch #`, `Label`, `Meter` (flexible width), `Clip`, `Gain (dB)`, `Pan`, `Solo/Mute` (optional).
  - Row height: `24px` (compact) or `32px` (comfortable).
  - Meter column uses the Canvas rendering described in Section 2.
- **Bottom — Status Bar:**
  - Sample rate, bit depth, channel count.
  - Drive mirroring status (Drive A/B free space, write activity).
  - MIDI/OSC connection status.

### 3.2 Take Browser & In-Place Metadata Editor

**Layout:** Two-pane view. Left: list of takes. Right: metadata editor.

```
+------------------------------------------+------------------------------------------------------+
| TAKE BROWSER                             | METADATA EDITOR                                      |
| Filter: [Scene: 42A] [Date: Today] [All] |                                                      |
|------------------------------------------|  Scene: [42A]    Take: [07]    Roll: [003]           |
| 42A-07  | 01:23:45  | 00:02:34 | CIRCLE |  Notes: [________________________________]          |
| 42A-06  | 01:20:11  | 00:01:12 | FALSE  |  Track Names:                                        |
| 42A-05  | 01:18:59  | 00:03:01 | CIRCLE |   01: [BOOM L]   02: [BOOM R]   03: [LAV 1] ...      |
| 42A-04  | 01:15:47  | 00:00:45 | WILD   |  Comments:                                           |
| 42A-03  | 01:14:02  | 00:02:10 | CIRCLE |  [________________________________________________] |
| ...     | ...       | ...      | ...    |                                                      |
|          |          |          |        |  [Save Metadata]  [Export Sound Report]              |
+------------------------------------------+------------------------------------------------------+
```

**Components:**
- **Take List:** Sortable by time, scene, take, duration, status. Each row shows status color chip (Circle=green, False=red, Wild=purple, Normal=gray).
- **Metadata Editor:** Inline editable fields. Changes are saved immediately to the take's metadata (stored in a sidecar JSON or embedded in WAV iXML/BEXT chunk).
- **Track Names:** Editable list of 64 track names.
- **Comments:** Free-form text area.

### 3.3 Sound Report Generator

**Layout:** Modal or dedicated screen. Preview pane + export options.

```
+---------------------------------------------------------------------------------------------------+
| SOUND REPORT GENERATOR                                                                            |
|---------------------------------------------------------------------------------------------------|
| Project: [Resonate_Demo]  Date: [2025-04-04]  Sound Mixer: [J. Doe]                               |
|                                                                                                   |
| [PREVIEW]                                                                                         |
| +-----------------------------------------------------------------------------------------------+ |
| | SOUND REPORT - Resonate_Demo - 2025-04-04                                                      | |
| | Scene | Take | Roll | Duration | Status | Notes                          | Track Names          | |
| |-------|------|------|----------|--------|--------------------------------|----------------------| |
| | 42A   | 07   | 003  | 00:02:34 | CIRCLE |                                | BOOM L, BOOM R, LAV 1| |
| | 42A   | 06   | 001  | 00:01:12 | FALSE  | False start                    | BOOM L, BOOM R, LAV 1| |
| | ...   | ...  | ...  | ...      | ...    | ...                            | ...                  | |
| +-----------------------------------------------------------------------------------------------+ |
|                                                                                                   |
| Export Format: [PDF] [CSV] [ALE]                                                                  |
| [Generate & Save]                                                                                 |
+---------------------------------------------------------------------------------------------------+
```

**Components:**
- **Preview:** Rendered HTML/CSS that mirrors the final PDF output.
- **Export Formats:**
  - **PDF:** Generated via Tauri backend (e.g., using `printpdf` or similar Rust crate). Includes project header, table, and optional footer with TC reference.
  - **CSV:** Simple comma-separated values for spreadsheet import.
  - **ALE (Avid Log Exchange):** Standard ALE 2.0 format for import into NLEs (Avid, Premiere, Resolve).
- **Options:** Include track names, include comments, date range filter.

### 3.4 Settings Screen

**Layout:** Tabbed interface. Left sidebar for categories, right pane for options.

```
+-------------------+--------------------------------------------------------------------------------+
| SETTINGS          | AUDIO ENGINE                                                                   |
|-------------------|--------------------------------------------------------------------------------|
| > Audio Engine    | Driver: [ASIO] [WASAPI] [CoreAudio]                                           |
| > Drive Mirroring | Device: [Focusrite USB ASIO]                                                  |
| > Track Templates | Sample Rate: [48000 Hz]  Buffer Size: [256 samples]                           |
| > MIDI / OSC      | Input Channels: [64]  Output Channels: [2]                                    |
| > Stream Deck     |                                                                                |
| > Foot Pedal      | [Apply] [Test]                                                                 |
| > Appearance      |                                                                                |
+-------------------+--------------------------------------------------------------------------------+
```

**Tabs & Options:**

- **Audio Engine:**
  - Driver selection (ASIO, WASAPI, CoreAudio).
  - Device selection dropdown.
  - Sample rate, buffer size.
  - Input/output channel count.
  - Test tone generator.
- **Drive Mirroring:**
  - Primary drive path, Mirror drive path.
  - Mirror mode: `Simultaneous`, `Sequential`, `Verify after write`.
  - Free space warnings.
- **Track Templates:**
  - Create/save/load track name templates (e.g., "Standard 8ch", "Cart 16ch").
  - Default gain/pan settings per track.
- **MIDI / OSC:**
  - MIDI input device, mapping for transport (Record, Stop, Play).
  - OSC IP/port, command mapping.
- **Stream Deck:**
  - Enable/disable Stream Deck integration.
  - Button mapping (Record, False Take, Circle, etc.).
- **Foot Pedal:**
  - Assign pedal actions (Record/Stop, False Take, Next Take).
- **Appearance:**
  - Timecode font size (48px/64px).
  - Meter orientation (Horizontal/Vertical).
  - Meter row height (Compact/Comfortable).
  - Color theme (Dark only, but allow accent color customization).

---

## 4. Keyboard Hotkey Map & Touch Targets

### 4.1 Global Hotkeys (Application-Wide)

| Action | Hotkey | Notes |
|--------|--------|-------|
| Record / Stop | `Space` | One tap records, a double tap (within 0.6 s) stops. |
| Record / Stop | `F9` | One press each. |
| Record (Start) | `Ctrl+R` | |
| Stop | `Ctrl+Space` | |
| Pre-Roll Toggle | `Ctrl+P` | |
| False Take | `Ctrl+F` | Marks current take as false, stops if recording. |
| Wild Track | `Ctrl+W` | Marks current take as wild track. |
| Circle Take | `Ctrl+Shift+C` | Marks current take as circle. |
| Next Take | `Ctrl+N` | Increments take number. |
| Previous Take | `Ctrl+Shift+N` | Decrements take number. |
| Clear All Clips | `Alt+C` | Clears clip latch on all channels. |
| Clear Clip (Ch N) | `Ctrl+Alt+<N>` | N = 1-9 for channels 1-9, 0 for 10. |
| Open Take Browser | `Ctrl+B` | Shows or hides it. |
| Screens | `Ctrl+1` ... `Ctrl+7` | In the order of the keys at the top. |
| Sides / Auto-Follow | `Ctrl+Shift+S` / `Ctrl+Shift+A` | |
| Open Sound Report | `Ctrl+Shift+R` | |
| Open Settings | `Ctrl+,` | |
| Toggle Meter View | `Ctrl+M` | Horizontal/Vertical. |
| Quit App | `Ctrl+Q` | |

### 4.2 Touch Target Requirements

- **Minimum Target Size:** `44 x 44 px` on all primary transport, arm, solo, mute, and one-tap metadata buttons (False Take, Wild Track, Circle Take) for Windows cart tablets.
- **Spacing:** Minimum `8 px` gap between destructive/mutually-exclusive controls (e.g., `REC` vs `FALSE TAKE`) to prevent fat-finger misfires on set.
- **Visual Feedback:** Immediate press state (`< 16 ms`) + persistent color-coded state rings (red = REC, amber = PRE-ROLL/ARMED, green = TC LOCKED).

---

## 5. Approved UI Refinements (Post-Render Review)
1. **No Standalone `★ CIRCLE` Button in Transport Bar:** Remove `★ CIRCLE` from the primary transport strip to reduce clutter; keep Circle toggleable inline inside the Take Browser / metadata editor.
2. **Tactile Scene & Take Steppers + On-Screen Keypad:** Both `SCENE` and `TAKE` have large, easy-to-hit decrement/increment buttons (`SCENE`: `-`, `+A`, `+#`; `TAKE`: `-`, `+`). Clicking either the Scene or Take value directly opens `SlateKeypadModal` — a touch-friendly on-screen number pad & A–Z slate keyboard (`48x48px` keys).
3. **Separate Headphone Monitor & Sound Report Panels:** `HeadphoneMonitorPanel` is strictly its own independent audio-monitoring strip. Sound Report (`PDF / CSV / ALE`) export lives cleanly in the Take Browser / Export toolbar — never combined into Headphone Monitoring.
4. **Full-Width Columnar Take Browser with Separate Clickable Cells:** Display rich metadata across distinct columns (`SCENE`, `TAKE`, `ROLL`, `TC START`, `DUR`, `TRACKS`, `FLAGS`, `NOTES`, `PLAY`). Clicking `SCENE` or `TAKE` independently opens inline edit / on-screen keypad for that specific field.

---

## 6. Approved Refinements (Full 4-Screen Suite Review)
1. **Take Browser Columns (`Screen 1`):** Drop `ROLL` from the default visible columns (redundant while viewing the active Roll; toggleable only when browsing "All Rolls") to maximize space for `SCENE`, `TAKE`, `TC START`, `DUR`, `TRACKS`, `FLAGS`, and `NOTES`.
2. **Compact Headphone Monitor (`Screen 1`):** Keep `HeadphoneMonitorPanel` ultra-compact (slim single-strip / ~15% width) so the Take Browser gets maximum width.
3. **Standard Crosspoint I/O Matrix (`Screen 2`):** Render the I/O Patchbay as a classic, dense pro-audio **crosspoint matrix** (like Dante Controller / RME TotalMix Matrix)—crisp square cells, clean solid crosspoint dots/checkmarks, row+column hover crosshair highlight, and NO connecting diagonal lines.
4. **Real-Time Waterfall Spectrogram (`Screen 4`):** Add a **Spectrogram** (time × frequency × intensity scrolling waterfall heatmap) alongside/toggleable with the FFT Spectrum Analyzer for spotting intermittent RF hits, camera fans, and HVAC cycles on set.
