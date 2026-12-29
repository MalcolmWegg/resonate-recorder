# QUESTIONS.md — Async Builder-to-Malcolm Question Inbox

Headless overnight builds MUST NOT stall or silently guess on genuine ambiguities.
Instead, log questions here using this format:

```markdown
### [OPEN] Q-YYYYMMDD-01 — Short Title
- **Milestone / Crate:** e.g. Milestone 1 (`rr-bwf`)
- **Context:** Concise description of the ambiguity.
- **Options:**
  1. **(Recommended)** Option A
  2. Option B
- **Temporary Action Taken:** e.g. Implemented Option A behind a clean config/trait boundary and continued; or skipped this submodule until answered.
```

When Malcolm answers a question, change `[OPEN]` to `[ANSWERED]`, record the decision, and the next run will apply it automatically.

---

### [ANSWERED] Q-20261223-01 — What PRE / PST on a mixer strip does
- **Milestone / Crate:** Hardening (`apps/desktop`, output mixer)
- **Context:** The button existed without a function and was labelled "ISO Pre-Fader vs Post-Fader". Recorded tracks are always raw (Q48, Q50), so it cannot be about the recording.
- **Options:**
  1. **(Recommended)** It sets where IFB 1 and IFB 2 take this track: `PST` follows the fader, `PRE` ignores it. MUTE cuts both.
  2. Per strip: which level its meter shows, instead of the one global PRE/POST button of Q50.
- **Temporary Action Taken:** Option 1, with `PST` as the default because that is what the IFB feeds did before.
- **Decision (Malcolm, 2026-12-26):** Option 1, as it is.

### [ANSWERED] Q-20261223-02 — Programme level under the private line
- **Milestone / Crate:** Hardening (`apps/desktop`, output mixer)
- **Context:** Q62 says where PRIVATE LINE goes, not what happens to the sound the boom op is listening to.
- **Options:**
  1. **(Recommended)** Turn it down by 20 dB while the line is open, as SLATE does.
  2. Leave it at full level and add the voice on top.
- **Temporary Action Taken:** Option 1.
- **Decision (Malcolm, 2026-12-26):** Option 1, as it is.

### [ANSWERED] Q-20261223-03 — Move false takes to `FalseTakes/`
- **Milestone / Crate:** Hardening (`apps/desktop`, takes)
- **Context:** The spec moves a false take to its own folder. The app tags the file on every drive but leaves it in place. Moving is a second change to a finished recording, on up to three drives, and breaks links post may already have made.
- **Options:**
  1. **(Recommended)** Leave the file where it is; the tag, the take list and the reports say it is false.
  2. Move it on every drive, as the spec says.
- **Temporary Action Taken:** Option 1; the documents say so.
- **Decision (Malcolm, 2026-12-26):** Option 1: the file stays where it is.

### [ANSWERED] Q-20261223-04 — WAV `cue ` marker where REC was pressed
- **Milestone / Crate:** Hardening (`rr-bwf`, recorder)
- **Context:** Q9 asks for a marker at the end of the pre-roll. `rr-bwf` can write it, the recorder never did. It changes the header of every file, so it wants one check in the editors you deliver to.
- **Options:**
  1. **(Recommended)** Write it, after one test file has been opened in Resolve, Avid, Premiere and REAPER.
  2. Leave it out; the pre-roll length is known from the settings.
- **Decision (Malcolm, 2026-12-24):** Write it, checked with `mediainfo` and `ffprobe`. Done. Still worth one look in Resolve, Avid, Premiere and REAPER before a job.

### [ANSWERED] Q-20261223-05 — Is the voice slate recorded?
- **Milestone / Crate:** Hardening (`apps/desktop`, SLATE)
- **Context:** Q62 sends SLATE to Mix L/R, IFBs and phones. The recorder writes the inputs, not Mix L/R, so the slate is in no file.
- **Options:**
  1. **(Recommended)** Record it on a track of its own, chosen in I/O Patch, off by default.
  2. Leave it out of the files.
- **Decision (Malcolm, 2026-12-24):** Option 1. Done: `RECORD SLATE ON` beside the talkback mic in I/O Patch, OUTPUTS.

### [ANSWERED] Q-20261223-06 — A real PIN for the guest lock
- **Milestone / Crate:** Hardening (`apps/desktop`)
- **Context:** The lock printed a PIN that did nothing. The text is now honest: no PIN, anybody can unlock.
- **Options:**
  1. **(Recommended)** Leave it without a PIN: a forgotten PIN on set is worse than a curious visitor.
  2. Add a PIN.
- **Temporary Action Taken:** Option 1.
- **Decision (Malcolm, 2026-12-26):** Option 1: no PIN.

### [ANSWERED] Q-20261223-07 — What the PREP key should do
- **Milestone / Crate:** Hardening (`apps/desktop`, title bar)
- **Context:** Q64 names PREP mode. The key changed a word on the screen and nothing else.
- **Options:**
  1. **(Recommended)** Leave it out until it has a purpose, for example bigger cells for building the patch before the day.
  2. Say what it should do and it comes back.
- **Temporary Action Taken:** The key is gone.
- **Decision (Malcolm, 2026-12-26):** Option 1: the key stays out.

### [ANSWERED] Q-20261223-08 — Strict NDA mode (Q54)
- **Milestone / Crate:** Hardening (`apps/desktop`, settings)
- **Context:** Sides and transcripts are always stored with the recordings. Settings, track names and speech models stay on the computer, and the key cannot move them: it goes back to OFF.
- **Options:**
  1. **(Recommended)** Make it move settings and track names to the recording drive; models hold nothing confidential and may stay.
  2. Move everything, models too (about 150 MB for each drive).
- **Answer (2026-12-24, work queue):** Option 1. Built. Folder names, interface, timecode mode and speech models stay on the computer.

### [ANSWERED] Q-20261223-09 — SAFE EJECT, `.mhl`, reports at NEW ROLL, DIT Wrap Pack
- **Milestone / Crate:** Hardening (`apps/desktop`, reports)
- **Context:** Q25, Q32 and the quick start promised these. The parts exist in the crates, the app has no key for them.
- **Options:**
  1. **(Recommended)** Build them in this order: reports by themselves at NEW ROLL, `.mhl` beside them, SAFE EJECT, Wrap Pack.
  2. Drop some of them.
- **Answer (2026-12-24, work queue):** Option 1. All four are built.

### [ANSWERED] Q-20261223-10 — Changing the recording folder
- **Milestone / Crate:** Hardening (`apps/desktop`, storage)
- **Context:** Each folder has its own take list, roll and scene. Format, track names and patch belong to the cart.
- **Options:**
  1. **(Recommended)** As it is: choosing a folder shows that folder's takes, the cart stays patched as it was.
  2. Take the track names from the folder as well.
- **Temporary Action Taken:** Option 1.
- **Decision (Malcolm, 2026-12-26):** Option 1: the cart stays patched as it was.

### [ANSWERED] Q-20261223-11 — MSI and EXE installers side by side
- **Milestone / Crate:** Hardening (packaging)
- **Context:** Both installers use the same folder. With both installed, removing the EXE one also deletes the app of the MSI one. EXE over EXE and MSI over MSI are fine.
- **Options:**
  1. **(Recommended)** Publish only the EXE installer and the portable zip.
  2. Keep both and warn on the download page.
- **Temporary Action Taken:** None; both are still built.
- **Decision (Malcolm, 2026-12-26):** Option 1: only the EXE installer and the portable zip. Built 2026-12-27.

### [ANSWERED] Q-20261223-12 — Output buffer length on Windows
- **Milestone / Crate:** Hardening (`apps/desktop`, outputs)
- **Context:** A longer output buffer gives fewer gaps in LTC OUT on a busy computer, and more delay in the headphones.
- **Options:**
  1. **(Recommended)** Keep it short, and decide after the test on the real interface.
  2. Longer buffer for LTC OUT only, if it has its own device.
- **Temporary Action Taken:** Option 1.
- **Decision (Malcolm, 2026-12-26):** Option 1: short, look again after the test on the real interface.

### [ANSWERED] Q-20261223-13 — High priority on Linux and Mac
- **Milestone / Crate:** Hardening (`rr-diagnostics`)
- **Context:** The high priority and the power mode are done on Windows only. Linux needs a right given by the system (rtkit or a group) to raise priority.
- **Options:**
  1. **(Recommended)** Windows now; Linux and Mac when they are used on a job.
  2. All three now.
- **Temporary Action Taken:** Option 1. The app asks all three to stay awake; only Windows has been checked.
- **Decision (Malcolm, 2026-12-26):** Option 2: high priority on Windows, Linux and Mac now. Built 2026-12-27; the Mac part is compiled, not tested.

### [ANSWERED] Q-20261224-01 — What 1-9 do on the PLAYBACK screen
- **Milestone / Crate:** Playback (`apps/desktop`)
- **Context:** "Playback needs a cue system 1-9." That can be places inside one recording, or files that are fired.
- **Options:**
  1. **(Recommended)** RECORDED TAKES: nine places in each take. SHOW CUES: 1-9 play the first nine files of the list.
  2. SHOW CUES: 1-9 are places inside the chosen song too (verse, chorus), and files are chosen with the arrows.
- **Decision (Malcolm, 2026-12-24):** Option 2, nine places in the chosen song. F9 stays one press.

### [ANSWERED] Q-20261224-02 — ASIO in the Windows download
- **Milestone / Crate:** Packaging (`apps/desktop`, feature `asio`)
- **Context:** The published build has no ASIO; it uses WASAPI, for which Dante Virtual Soundcard has to be set to WDM. Since October 2025 Steinberg also offers the ASIO SDK under GPLv3, which can be combined with our AGPLv3. It does not cover our commercial licence; that needs Steinberg's own (free) agreement. A build with ASIO was tested with FlexASIO only.
- **Options:**
  1. **(Recommended)** Use the GPLv3 SDK for the public build, and switch it on in the release workflow after a test with a real ASIO interface.
  2. Leave it out.
- **Decision (Malcolm, 2026-12-24):** ASIO is part of the app: option 1, without waiting for the test with a real interface. Still open: Steinberg's own agreement before a commercial licence is sold.

### [ANSWERED] Q-20261224-04 — A take when the battery is empty
- **Milestone / Crate:** Hardening (`apps/desktop`, power)
- **Context:** Windows puts the computer to sleep by itself when the battery is almost empty (5 % as a rule). A take that is still open then may never be closed properly.
- **Options:**
  1. **(Recommended)** Roll until the very moment Windows goes to sleep, then close the take. Nothing is lost before that. Closing the lid or pressing Sleep with more than 15 % left keeps the take rolling, as before.
  2. Close the take earlier, at a fixed level such as 7 %.
- **Temporary Action Taken:** Option 1. On Linux nothing tells the app in time; there the file is secured every second and repaired at the next start.
- **Decision (Malcolm, 2026-12-26):** Option 1: roll until Windows goes to sleep.

### [ANSWERED] Q-20261224-03 — More against stutter and bad ASIO drivers
- **Milestone / Crate:** Hardening (`rr-diagnostics`, `apps/desktop`)
- **Context:** "Is there more we can do on the Windows DPC side in the program?" The delays come from drivers in Windows; a program cannot lower them, only hold out and name the culprit. Done: high priority, "Pro Audio" sound thread, no power saving, half a second of reserve on the Windows line, ASIO drivers tried in a process of their own.
- **Options:**
  1. **(Recommended)** Name the driver that causes the stutter. Windows only tells this to an administrator, so it would be a button that asks for permission, never during a take. The reading of the data exists (`etw_dpc.rs`), the measuring does not.
  2. Record ASIO in a process of its own, so that a driver that crashes during a take cannot end the app. The larger job.
  3. Both, in this order.
  4. Leave it.
- **Decision (Malcolm, 2026-12-24):** Both (option 3).

### [ANSWERED] Q-20261224-05 — Which takes are copied without asking when a drive comes back?
- **Milestone / Crate:** Hardening (`apps/desktop`, delivery)
- **Context:** A backup card may be changed every day. Copying all older takes to each new card would fill it.
- **Options:**
  1. **(Recommended)** Only takes that a connected backup drive should have got and did not. Closing a roll also copies takes of that roll that never had a backup.
  2. Every take in the list that is not on the drive.
- **Temporary Action Taken:** Option 1.
- **Decision (Malcolm, 2026-12-26):** Option 1: only takes that a connected backup drive missed.

### [ANSWERED] Q-20261224-06 — Auto-Roll with timecode that runs already
- **Milestone / Crate:** Hardening (`apps/desktop`, Auto-Roll)
- **Context:** Cameras on REC RUN start their timecode with each take. A timecode box or a camera on FREE RUN sends it all day, so it says nothing about a take.
- **Options:**
  1. **(Recommended)** Only a start of the timecode rolls. If it runs already, the badge says `AUTO-ROLL WAITS`, and REC works by hand.
  2. Roll at once whenever timecode is there.
- **Temporary Action Taken:** Option 1.
- **Decision (Malcolm, 2026-12-26):** Option 1: only a start of the timecode rolls.

### [ANSWERED] Q-20261224-07 — A switch back to ASIO inside the app?
- **Milestone / Crate:** Hardening (`apps/desktop`, ASIO)
- **Context:** ASIO drivers now run in a process of their own. A switch for the old way was thought of, in case a driver does not work like that. The old way ends the app when a driver crashes, and it would be a second path to keep right.
- **Options:**
  1. **(Recommended)** No switch. A driver that does not work this way can still be used through the Windows (WASAPI) line.
  2. Keep both ways, with a setting.
- **Temporary Action Taken:** Option 1.
- **Decision (Malcolm, 2026-12-26):** Option 1: no switch.

### [ANSWERED] Q-20261225-01 — Should the recorder roll again by itself after it has crashed in a take?
- **Milestone / Crate:** Hardening (`apps/desktop`, recorder and window apart)
- **Context:** With RECORDER AND WINDOW APART on, a recorder that crashes is back after about 5 seconds. The take up to the crash is saved and repaired.
- **Options:**
  1. It comes back stopped, with a red message, and waits for REC. Nothing is recorded that nobody asked for.
  2. **(Recommended)** It starts a new take by itself as soon as the interface is open, with the same scene and a note. A few seconds are lost instead of everything until somebody looks at the screen.
- **Temporary Action Taken:** Option 1.
- **Decision (Malcolm, 2026-12-26):** Option 2: it starts a new take by itself, same scene, with a note. To build.

### [ANSWERED] Q-20261225-02 — When does RECORDER AND WINDOW APART become the normal way?
- **Milestone / Crate:** Hardening (`apps/desktop`)
- **Context:** It works in the test machines on Windows and Linux. It has not seen a real interface, a real shoot or a Mac.
- **Options:**
  1. **(Recommended)** Off until it has done a few days on a real cart, then on for everybody in Windows and Linux.
  2. On at once.
- **Temporary Action Taken:** Option 1.
- **Decision (Malcolm, 2026-12-26):** Option 1: off until it has done a few days on a real cart.

### [ANSWERED] Q-20261225-03 — Should the file get a new name when scene or take number is changed later?
- **Milestone / Crate:** Take list (`apps/desktop`)
- **Context:** A take `14_T03.WAV` that is changed to scene 15 says scene 15 inside the file, in the list and in the reports, and the file is still called `14_T03.WAV`. That was so before and is the same for several takes at once.
- **Options:**
  1. **(Recommended)** The file keeps its name. What was already copied to somebody else can still be matched.
  2. The file gets the new name on both drives.
- **Temporary Action Taken:** Option 1.
- **Decision (Malcolm, 2026-12-26):** Option 2: the file gets the new name on both drives. Built 2026-12-27.

### [ANSWERED] Q-20261225-04 — Radio mics of Sound Devices A20, Wisycom, Lectrosonics and Spectera
- **Milestone / Crate:** Remote control (`rr-control`)
- **Context:** None of these makers publishes how their receivers are read over the network. What was in the code was made up. Sennheiser EW-DX from firmware 4 uses another, encrypted way with a password.
- **Options:**
  1. **(Recommended)** Ask the makers for their documents, those first that you use yourself, and build each with a real receiver at hand.
  2. Watch the traffic between a receiver and the maker's own program. Can break with every firmware.
- **Temporary Action Taken:** Option 1. They are not offered in Settings.
- **Decision (Malcolm, 2026-12-26):** He uses Shure or Sennheiser EW-DX; which one, and the EW-DX firmware, is still to be asked. A20, Wisycom, Lectrosonics and Spectera are not needed now.

### [ANSWERED] Q-20261225-05 — Mixing Station: which console, and is its desktop program on the cart?
- **Milestone / Crate:** Remote control (`rr-control`)
- **Context:** Mixing Station can be asked from outside only in its desktop version, with the port switched on there. The names of its values are different for each console, and it shows the list only while a console is connected. The addresses in the code were made up.
- **Options:**
  1. **(Recommended)** You name the console and save that list once from your cart (it is shown at `http://localhost:<port>` in a browser). Track names then fill empty tracks only.
  2. Leave it out of v1.0.0.
- **Temporary Action Taken:** Not offered in Settings.
- **Decision (Malcolm, 2026-12-26):** Allen & Heath dLive or Avantis; which one is still to be asked. Mixing Station may run on the cart computer or on another device on the network, so the address must be free to choose. To build.

### [ANSWERED] Q-20261225-06 — FALSE TAKE while recording: one press or two?
- **Milestone / Crate:** Slate deck (`apps/desktop`)
- **Context:** FALSE TAKE also ends a take in progress. Space was made a double tap so that nobody ends a take by accident.
- **Options:**
  1. **(Recommended)** Two presses within 3 s while recording, one when stopped.
  2. One press, as before.
- **Temporary Action Taken:** Option 1.
- **Decision (Malcolm, 2026-12-26):** Option 1: two presses while recording.

### [ANSWERED] Q-20261225-07 — Songs and sample pads are gone after a restart
- **Milestone / Crate:** Playback (`apps/desktop`)
- **Context:** The app gets a dropped song without the place it came from, so after a restart the cue list and the pads are empty.
- **Options:**
  1. **(Recommended)** Keep a copy of each song with the show (in STRICT NDA mode on the recording drive) and bring the list back at the start.
  2. Leave it: load the songs again.
- **Temporary Action Taken:** Option 2, nothing changed.
- **Decision (Malcolm, 2026-12-26):** Option 1: keep a copy of each song with the show and bring the list back. To build.

### [ANSWERED] Q-20261225-08 — A driver out of step in the middle of a take: restart it without asking?
- **Milestone / Crate:** Windows ASIO (`apps/desktop`)
- **Context:** The sound of such a driver is of no use until it is started again. That costs a short silence, about 0.15 to 0.6 s in the test machine, perhaps more with a real interface. A false alarm would cost the same in a good take; there was none in the tests.
- **Options:**
  1. **(Recommended)** Restart at once, say so, and write it into the notes of the take.
  2. Only warn while recording; the operator presses RESTART DRIVER.
- **Temporary Action Taken:** Option 1.
- **Decision (Malcolm, 2026-12-26):** Option 1: restart at once.

### [OPEN] Q-20261229-01 — Place by timecode: files that do not fit exactly
- **Milestone / Crate:** Delivery (`rr-storage`, `apps/desktop`)
- **Context:** Some packs write another sample rate than the cart, or no timecode. A file that begins at 00:00:00:00 looks the same as one without timecode.
- **Options:**
  1. **(Recommended)** Refuse those files and say why. False takes are left out.
  2. Convert the sample rate. Changes the sound of the pack a little and needs more tests.
- **Temporary Action Taken:** Option 1.

### [OPEN] Q-20261229-02 — The third drive: copy while a take rolls?
- **Milestone / Crate:** Drives (`apps/desktop`)
- **Context:** The two live drives are written while the take rolls. A third one written live would be one more thing that can slow the others down.
- **Options:**
  1. **(Recommended)** Copy after STOP. Copies of earlier takes go on slowly while a take rolls.
  2. Write it live, as the backup drive.
- **Temporary Action Taken:** Option 1.

### [OPEN] Q-20261229-03 — Timecode over MIDI: also send it?
- **Milestone / Crate:** Timecode (`rr-timecode`)
- **Context:** The recorder reads it. LTC OUT already gives timecode to other machines.
- **Options:**
  1. **(Recommended)** Input only.
  2. Send it as well, for a DAW without LTC.
- **Temporary Action Taken:** Option 1.
