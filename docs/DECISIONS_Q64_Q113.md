# Resonate Recorder — Locked UI/UX Decisions (Q64–Q113)

> **Status:** LOCKED by Malcolm on 2026-12-18.
> **Scope:** Authoritative UI/UX blueprint for `apps/desktop` and the iPad/LAN Companion. Never contradict these decisions without explicit approval.

---

## 1. Top Bar, Navigation & Window Layout (Q64–Q68)
- **Q64 (Top Bar Density):** Keep **1 compact row**; tuck secondary controls (`PREP`, `UI SCALE`, `PIN`) into a compact overflow menu (`⋮`) so primary navigation, drives, and DPC stay uncluttered.
- **Q65 (Production Sides Navigation & Look):**
  - Available as **both** a collapsible Cart drawer AND a full primary `SIDES` tab, plus **2nd-monitor OS Pop-Out** AND **iPad / LAN browser view**.
  - Must read like a **real digital PDF screenplay page** (NOT dark UI form boxes), highlighting active dialogue directly on the script page in the character/track color.
  - Must intelligently **strip call sheets / cover sheets / non-sides pages** on import (and allow manual page/section selection inside the app).
- **Q66 (Startup State):** Launch **straight into the last Project & Cart view**; show a compact first-run quick-setup card **only** if no Audio Interface or Primary Folder is configured yet.
- **Q67 (Multi-Monitor Workflow):** Support **both** clean single-screen bag/laptop layout AND **first-class dual-screen cart workflow** (real OS pop-out windows via Tauri for Sides, Big Meters, and Show Playback).
- **Q68 (Window Chrome):** Standard Windows title bar (for native snapping & `Alt+Tab`) plus `F11` Fullscreen toggle.

---

## 2. Transport & Slate Hero Bar (Q69–Q73)
- **Q69 (Transport Dock Placement):** **Bottom-center anchored dock** (closer to thumb/touchscreen on cart).
- **Q70 (Giant Timecode Readout):** Huge (`40–48px` monospace — Green locked, Red rolling, Amber free-run/unlocked) with **elapsed Take Timer** directly underneath.
- **Q71 (Scene / Take / Roll Editing):** Direct **inline typing** for keyboard speed + **tap-and-hold or keypad icon** to open the big touch-friendly Slate Keypad modal.
- **Q72 (Quick-Tag Buttons on Transport):** **Minimal** — only `FALSE TAKE` in the Transport dock; `★ CIRCLE`, `WILD`, `ROOM TONE`, `MOS` live inside Take Browser rows.
- **Q73 (Live Take Notes):** Always-visible single-line Notes input + **1-tap preset chips** (`Plane`, `Genny`, `Rustle`, `Overlap`, `Great Alt`) right next to it.

---

## 3. Meters, Track Strips & Visual Ballistics (Q74–Q78)
- **Q74 (Default Meter Orientation):** **Horizontal bars** by default (Boom Recorder / Metacorder style) with a 1-click **`H / V`** toggle in the meter header.
- **Q75 (Track Row Density):** **16–20 balanced rows** default on 1080p, plus a **`COMPACT / NORMAL / LARGE`** row-height toggle (supporting up to 32 rows without scrolling).
- **Q76 (Meter Style & Ballistics):** **Reaper / Pro Tools snappy digital peak meters** — smooth crisp bar (not forced chunky LED blocks), fast peak decay, thin white peak-hold tick, `-60..0 dBFS` broadcast/DAW feel.
- **Q77 (Numeric dBFS Readout):** Live peak numeric readout (`-14.2`) to the right of each bar, throttled to `~4 Hz` for clean legibility.
- **Q78 (Meter Idle & Armed State):** Completely dark trough when silent (`< -58 dBFS`, zero colored pixels). Clearly distinguish armed vs. unarmed tracks by visually muting/dimming unarmed strips and highlighting armed tracks.

---

## 4. Track Naming, Arming, Soloing & Grouping (Q79–Q83)
- **Q79 (Track Renaming):** **Single-click** track name to edit inline; `Enter` or `Tab` jumps immediately to the next track name.
- **Q80 (Fast Multi-Track Arming):** Support **both** click-and-drag swipe down the `ARM` column AND `Shift+Click` range + `ARM ALL / DISARM ALL` header control.
- **Q81 (Track Color Coding):** **Auto-colored by role** (`Mix` amber, `Boom` green, `Lavs` cyan, `Plant` purple, `LTC` gray) with manual color-swatch override per track.
- **Q82 (Roll Focus Mode):** Manual **`ALL CH` vs `ARMED ONLY`** toggle button (so a 64ch interface shows only the armed tracks you are recording).
- **Q83 (Stereo Link Indicator):** Small **`LINK`** chain icon between odd/even pairs (`1–2`, `3–4`, ...) coupling Arm + Solo + Pan.

---

## 5. Take Browser & Playback Bar (Q84–Q88)
- **Q84 (Take Browser Placement):** **Collapsible drawer** (hidden by default until clicking `TAKES`, giving full vertical height to the meters on the Cart view).
- **Q85 (Clicking a Take Row):** Single-click selects & loads take; click `▶` (or press `Space`) to play; **double-click plays immediately**.
- **Q86 (Inline Metadata Editing):** `Scene`, `Take`, `★ Circle`, `False`, `Wild`, and `Notes` all editable inline with automatic non-destructive BWF iXML re-tag.
- **Q87 (Waveform Preview):** Mini scrubber waveform bar in `TakePlaybackBar` (click anywhere to seek, shows clip markers).
- **Q88 (Take Browser Filter Chips):** Quick filter pills (`ALL | ★ CIRCLED | THIS SCENE | TODAY'S ROLL`) + search box searching both Notes and Whisper transcripts.

---

## 6. Production Sides Drawer, Script Page & Pen Markup (Q89–Q93)
- **Q89 (Sides Visibility):** Auto-open Sides when a PDF/FDX is imported, and remember open/closed state across restarts.
- **Q90 (Digital Script Page + Stylus/Pen Markup):** Default to a **Digital Script Page** view (clean screenplay typography & page layout, colored dialogue highlights, call-sheet/non-sides stripping + page selector, plus `RAW PDF` toggle) **with a built-in Pen / Apple Pencil / Touch markup layer** so the mixer or Boom Op can hand-mark the sides directly on screen.
- **Q91 (Clicking Dialogue Lines):** Keep **dialogue text passive** (so pen markup & scrolling never trigger accidental playback); trigger playback strictly from a clean **`▶`** button next to each dialogue block.
- **Q92 (Auto-Follow Style):** Both — soft colored highlight directly over the active dialogue on the script page + sticky **`NEXT UP: [CH 06] SARAH`** banner at top.
- **Q93 (Sides Zoom):** Dedicated **`A- / A+`** zoom controls in the Sides header (plus pinch-to-zoom on iPad/touch), independent of global UI scale.

---

## 7. I/O Routing Matrix & Patchbay (Q94–Q98)
- **Q94 (Live Signal LEDs):** Tiny live green/amber activity LED next to every hardware input row in the matrix so tapping a mic immediately reveals its hardware channel.
- **Q95 (64ch Pagination):** Sticky left input-label column + sticky top track header + **`1–16 | 17–32 | 33–48 | 49–64`** bank tabs.
- **Q96 (I/O Presets):** Save/load I/O routing via Settings JSON profile (`resonate-profile.json`) — no extra preset bar clutter in Patchbay.
- **Q97 (Channel Count Mismatch):** Keep all configured cart tracks visible and active as-is even when a smaller (e.g., 2ch) interface is selected.
- **Q98 (Headphone Output Bar in Patchbay):** Dedicated bottom bar showing `HP OUT` device + `L-R Mix / Solo / PFL / Dim -20dB` + live volume slider.

---

## 8. Show Playback, Thumper & Sample Pads (Q99–Q103)
- **Q99 (Playback Layout):** Split layout — Top: Large Waveform + Beat Grid + Markers + A-B Loop; Bottom-Left: Cue Playlist; Bottom-Right: Sample Pads + Multi-Bus Outputs.
- **Q100 (Sample Pads):** Clean touch pads with **hotkey / mode badges tucked away inside a collapsible menu** so pads stay uncluttered.
- **Q101 (Thumper & BPM Controls):** Prominent `TAP BPM` + visual pulsing beat LED + `THUMPER 50Hz` + `CLICK TO EARWIG` + **direct numeric BPM punch-in** + **Auto-BPM detection**.
- **Q102 (Stop vs Panic):** Regular **`STOP`** button is enough (no extra panic/fade button clutter).
- **Q103 (Loading Audio):** Drag-and-drop `.wav` / `.mp3` / `.flac` straight from Windows Explorer onto the Cue list or any Sample Pad (plus Browse button).

---

## 9. Settings, Storage & Audio Setup UX (Q104–Q108)
- **Q104 (Folder Picker):** Native Windows **Browse Folder** dialog button next to each Primary / Backup / 3rd Mirror path box.
- **Q105 (Audio Setup Feedback):** Live mini input meter + **`TEST HEADPHONES (1 kHz 1s)`** button directly inside `Settings → Audio Engine`.
- **Q106 (Top-Bar Drive Pills):** Show real **free GB + estimated recording hours remaining** at current armed tracks / sample rate / bit depth with green/amber/red fill bar.
- **Q107 (Sun / Exterior Mode):** High-contrast **pure-white background + jet-black text + bold black borders** built for direct sunlight.
- **Q108 (Settings Persistence):** **Auto-save every setting immediately** (audio device, meter decay, folders, theme, scale, track names, drawer state) so restarting restores the exact cart.

---

## 10. Alerts, Safety & Cart Ergonomics (Q109–Q113)
- **Q109 (Non-Critical Notifications):** **Static status text in a footer bar only** (no floating pop-up toasts).
- **Q110 (Confirmations):** **Instant (no popup)** for `REC`, `STOP`, `False Take`, `Circle`, `Arm`, `Solo`. **Confirm ONLY** for `Delete Take`, `Wipe/Reset Project`, and `Close App while Rolling`.
- **Q111 (Right-Click Context Menus):** Yes — right-click a Track (Rename, Color, Link, Arm, Solo, Hide) and right-click a Take (Play, Circle, False Take, Open in Explorer, Export Transcript, Delete).
- **Q112 (Keyboard Shortcut Cheat-Sheet):** **Both** — press `?` or `F1` anytime for a translucent overlay (dismisses on `Esc`/click) AND list shortcuts in Settings.
- **Q113 (Visual Polish North Star):** Fix all three prototype tells:
  1. Upgrade meters & typography to **Reaper / hardware-instrument precision** with crisp spacing and zero visual clutter.
  2. Eliminate competing small boxes/buttons on the Cart screen (compact top bar, bottom-center transport dock, collapsible Take Browser).
  3. Redesign **Sides** as a real digital script page (with pen markup & iPad LAN view) and **Playback** as a pro audio deck instead of dark web forms.
