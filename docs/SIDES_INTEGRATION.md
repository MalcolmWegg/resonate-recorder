# SIDES_INTEGRATION.md — Production Sides & Call-Sheet Auto-Follow Spec

## 1. Supported On-Set Input Formats
- **Screenplay PDF Sides:** Parse standard Courier screenplay PDFs, including:
  - Automatic detection and splitting of **2-up half-page sides** layouts.
  - Automatic stripping of diagonal/repeated **watermarks** (`"DO NOT COPY"`, mixer name overlays) and page headers/footers.
  - Detection and visual badging of **revision asterisks (`*`)** so overnight dialogue changes stand out immediately.
  - Extraction of Scene headings/numbers (`42A`, `17`, `19C`), Character cues, Parentheticals, Action lines, and Dialogue blocks.
- **Call Sheet PDF / CSV:** Auto-extract the day's **Shoot Order** (scene sequence) and **Cast List** (`Character -> Actor`) to pre-populate Scene quick-pickers and suggest Lav track names.

## 2. Display Modes & Placement
- **Default Interactive Clean Text View:** Crisp dark-mode screenplay typography with color-coded Character blocks, `[CH ##]` Lav track pills, revision `*` markers, and live auto-follow highlighting.
- **1-Tap Raw PDF Fallback Toggle:** Instant toggle to inspect the original unmodified PDF page if unusual formatting or handwritten script-sup notes exist.
- **Flexible UI Placement:**
  1. Collapsible right-side drawer on single-screen laptops/tablets.
  2. Detachable **Pop-Out Sides Window** for a 2nd cart monitor.
  3. **Live LAN Web Companion Sync:** Streams active Scene, color-coded Sides, and live auto-follow cursor to the Boom Operator's iPad/phone over cart Wi-Fi.

## 3. Track-Matched Color Highlighting & Safe Interaction
- Bind each Character in the Sides to their assigned Lav track (auto-matched by track name or 1-click picker).
- Color-code every dialogue block for that Character using their exact Lav track color and display a compact **`[CH ##]`** pill beside their name.
- **Safety Rule:** Clicking a Character name in the Sides MUST NEVER arm, disarm, or mute a live track (preventing accidental mid-take misfires).

## 4. Live Auto-Follow & Post-Record Line-to-Take Jump
- **Auto-Scene Jump:** Changing `SCENE` on the cart automatically jumps the Sides panel (and Boom Op LAN view) to that scene.
- **Live `whisper.cpp` Auto-Follow (Non-RT Background Thread):** Fuzzy-matches live spoken words against the active scene's dialogue to highlight the **currently spoken line** and subtly pulse the **NEXT speaker's track strip** (`NEXT: CH 06 SARAH`). Manual touch/scroll immediately pauses auto-follow until re-engaged.
- **Line-to-Take Playback Link:** After takes are recorded and indexed in the background, clicking any dialogue line in the Sides displays take badges (e.g., `T01 01:18:24 · T03 01:24:11`) — clicking a badge jumps **Take Review Playback** straight to that exact line.
