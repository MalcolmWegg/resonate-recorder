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
- **Original pages first:** A PDF opens as its own pages, with the spoken line, take links, cues, track colours and ink on top. TEXT PAGE shows the extracted text.
- **Call sheet apart from the sides:** Pages of a call sheet attached to the sides are left out of the script and open with the CALL SHEET key, over the script, which keeps its place. A call sheet that comes as its own PDF goes to the same key and never replaces the sides. BACK TO SIDES or Esc closes it. A scanned one is imported under the CALL SHEET tab.
- **1-Tap Raw PDF Fallback Toggle (replaced by the line above):** Instant toggle to inspect the original unmodified PDF page if unusual formatting or handwritten script-sup notes exist.
- **Flexible UI Placement:**
  1. Collapsible right-side drawer on single-screen laptops/tablets.
  2. Detachable **Pop-Out Sides Window** for a 2nd cart monitor.
  3. **Live LAN Web Companion Sync:** Streams active Scene, color-coded Sides, and live auto-follow cursor to the Boom Operator's iPad/phone over cart Wi-Fi.
     - The main window pushes the live scene (heading, lines with dual dialogue, lav colours and `CH ##` pills, current line, next-speaker label, pinned cues) whenever the scene, script, line or cues change. Cues pinned on the tablet appear in the desktop drawer.
     - Page at `http://<cart-ip>:8787/`: screenplay layout in large type, sticky timecode / REC / scene / take header, auto-scroll to the current line with the next speaker marked, landscape layout, bright-light theme, Add to Home Screen (manifest + Apple meta tags), and a reconnecting banner with auto-reconnect. Self-contained, no CDN.
     - Optional "View sides without PIN" (Settings, off by default) lets the Boom Op / Script Sup view and pin cues without it; REC / STOP / slate always need the PIN.
     - LAN only, behind the 6-digit PIN (the WebSocket carries the session token as the `rr-token.<token>` subprotocol). Not exposed through the Cloudflare tunnel.
     - Script text from an imported PDF is always rendered as text (`textContent`), and only `#RGB` / `#RRGGBB` colours are used. Tapping a line only picks where a cue is pinned; it never touches a track.

## 3. Track-Matched Color Highlighting & Safe Interaction
- Bind each Character in the Sides to their assigned Lav track (auto-matched by track name or 1-click picker).
- Color-code every dialogue block for that Character using their exact Lav track color and display a compact **`[CH ##]`** pill beside their name.
- **Safety Rule:** Clicking a Character name in the Sides MUST NEVER arm, disarm, or mute a live track (preventing accidental mid-take misfires).

## 4. Live Auto-Follow & Post-Record Line-to-Take Jump
- **Auto-Scene Jump:** Changing `SCENE` on the cart automatically jumps the Sides panel (and Boom Op LAN view) to that scene.
- **Live `whisper.cpp` Auto-Follow (Non-RT Background Thread):** Fuzzy-matches live spoken words against the active scene's dialogue to highlight the **currently spoken line** and subtly pulse the **NEXT speaker's track strip** (`NEXT: CH 06 SARAH`). Manual touch/scroll immediately pauses auto-follow until re-engaged.
- **Line-to-Take Playback Link:** After takes are recorded and indexed in the background, clicking any dialogue line in the Sides displays take badges (e.g., `T01 01:18:24 · T03 01:24:11`) — clicking a badge jumps **Take Review Playback** straight to that exact line.
