# Resonate Recorder — 30-Second Production Cart Quick Start

Designed around the **30-Second First Roll** rule: launch on a fresh Windows cart laptop, pick your audio interface and shoot drives, and roll with battle-tested film defaults (`48 kHz / 24-bit Poly BWF`, `23.976 fps`, `-20 dBFS` ref, `5 s` pre-roll, `S001` / `T01`, `{PROJECT}/{ROLL}/{SCENE}_{TAKE}.WAV`).

---

## 1. Choose Your Windows Distribution

### Option A — Standard Windows Installer (`-setup.exe`)
1. Verify checksum against `SHA256SUMS.txt`:
   ```powershell
   Get-FileHash ".\Resonate.Recorder_<ver>_x64-setup.exe" -Algorithm SHA256
   ```
2. Run it. A copy that an older `.msi` put in is removed first: answer YES when Windows asks. Takes and settings stay. Settings and downloaded Whisper models are stored under `%LOCALAPPDATA%\ResonateRecorder\`.

### Option B — Zero-Install Portable USB Edition (`-win64-portable.zip`)
1. Extract `ResonateRecorder-v<ver>-win64-portable.zip` directly onto a fast USB-C SSD or cart thumb drive.
2. **Keep `portable.flag` beside `ResonateRecorder.exe`.** All settings, profiles, cache, and offline Whisper models stay strictly inside `./resonate-data/` with **zero writes to Windows AppData or Registry**.
3. For studio-confidential shoots: Sides, scripts and transcripts are always stored with the recordings (`.resonate/` and next to each take), never on the computer. Track names, patch, cue points, pen marks and name templates are kept on the computer (or in `./resonate-data/` in the portable edition).
   - **STRICT NDA MODE** (Settings, SYSTEM & MODELS) moves these, and the songs and sample pads, to `.resonate/config/` on the recording drive, with a copy on the backup, and takes them off the computer. Restart the app once after you turn it on: the open windows still have traces, the next start removes them.
   - On the computer stay the names of the recording folders, the interface, the timecode mode and the speech models. A deleted file can be recoverable with special tools: turn the mode on before you type the first name.
   - Each drive brings its own show: when you pick its folder, its track names and patch are loaded. An empty drive takes over the names that are on the cart now.
   - Drive not connected at the start: the app says so and starts with default names. Nothing on the drive is overwritten. Connect it and start again, or pick its folder.

---

## 2. First Roll in 30 Seconds

1. **Launch:** On Day 2+, Resonate Recorder automatically re-opens your last Project, Roll (`S001`), Track Template, and runs silent Crash-Recovery + DPC Pre-Flight checks (Q29).
2. **Select Interface & Drives:** Open `Settings → Audio Engine` (on Windows an interface with an ASIO driver is listed twice: `ASIO: …` is its maker's driver, usually with all inputs; the other line is Windows' own and holds out longer when the computer stutters: take it if it has all your inputs. Only one ASIO device at a time, so take the same one for input and output. Dante Virtual Soundcard: ASIO mode for the `ASIO:` line, WDM for the other) and `Drive Mirroring` (bind Primary SSD + Backup SSD/SD by Windows Volume GUID, Q24).
   - **Before the first take of the day:** arm the tracks, then `REPORTS & DPC → RUN ONE-MINUTE TEST`. It writes a minute of sound to your drives as the next take would, and says READY or names what would not hold.
3. **Arm & Name Tracks:** Click track cells to edit actor names or load a saved Track Template. The cart starts with 16 tracks; `Settings → Audio Engine → TRACKS` makes it 32, 48 or 64. Track 16 listens to LTC and is excluded from recording and headphones, unless you take the tick off there. 64 tracks from Dante: [step by step](DANTE_64_TRACKS.md).
4. **Roll:** Press **`Space`** (or **`Ctrl+R`** / **`F9`** / Center Foot Pedal) to start recording with `5 s` pre-roll. The file's timecode is that of its first sample, so of `TC_start - 5 s`. The point where you pressed REC is a marker in the file, `REC START` (WAV `cue `, Q9).
   - **Hands free:** `AUTO-ROLL` (click the big timecode) rolls when the camera's timecode starts and stops 2 s after it stops. For cameras on REC RUN; a box that runs all day starts nothing.
5. **Cut:** Double-tap **`Space`**, or press **`F9`** or **`Ctrl+Space`** once, to stop. Take auto-increments immediately (`T01 → T02`, Q3).
6. **False Take:** Press **`Ctrl+F`** or Left Foot Pedal to mark the last take false: in the file itself on every drive, and struck through on Sound Reports (Q21). The Take counter goes back by 1. The file stays where it is; it is not moved to a `FalseTakes/` folder.

### If something went wrong

The app keeps a small file on this computer that says when and where something failed inside it: `error-log.txt`, in `%LOCALAPPDATA%\ResonateRecorder\config\`, or in `resonate-data\config\` beside the program in the portable edition. When it is full (1 MB) it becomes `error-log-older.txt` and a new one begins, so there are never more than two. Please send both with a report of a fault; the app itself never sends anything.

Names of shows, scenes, takes and files, and notes, are left out. The name of a sound device can be in it. In STRICT NDA MODE it only says when and where in the program it failed, and what was in it is deleted when you turn the mode on.

---

## 3. Essential On-Set Shortcuts & Foot Pedal Defaults

| Trigger | Action | Safe While Typing Notes? (Q26) |
| :--- | :--- | :--- |
| `Space` | Tap = Record, double tap = Stop | Disabled when typing in text fields |
| `Ctrl+R` / `F9` | Record / Stop (always active) | **Yes — always works** |
| `Ctrl+F` | False Take | **Yes** |
| `Ctrl+Shift+D` | Restart the audio driver when the sound is robotic, crackles or is on the wrong channels (twice while recording: a short silence, the take goes on) | **Yes** |
| `Ctrl+W` | Wild Track toggle | **Yes** |
| `F8` | SLATE: tap = stays on, hold = talk while held | **Yes** |
| `F7` | PRIVATE LINE to the Boom Op: tap = stays on, hold = talk while held | **Yes** |
| `Alt+C` | Clear All Clip Latches | **Yes** (also auto-clears on REC, Q14) |
| USB 3-Pedal (Q44) | Left = False Take · Center = REC/STOP · Right = PTT Slate | **Yes** |

---

## 4. DIT Handoff & Spare-Laptop Swaps

- **New Roll (`S001 → S002`, Q25):** Click `NEW ROLL` to go on in `S002` with all Track Names. The closed roll gets its `PDF`, `CSV`, `ALE` and `RPP` report and the checksum lists `S001.mhl` and `S001.sha256` by itself, in its folder on every recording drive. Every file is read back from the drive for that. A message says when it is done. If you roll meanwhile, it waits and goes on after the take. When you change a note later, the lists follow.
- **Sound Reports:** Open `Reports`, choose the roll and `PDF`, `CSV`, `ALE` or `RPP`, then `GENERATE & SAVE`. The report is saved in the roll's folder on every recording drive; a drive that did not take it is named.
- **Changing several takes:** Open `TAKES`, press `SELECT` (or `Ctrl` + click on a take), tick the takes (`Shift` + click takes all in between) and press `EDIT n TAKES`. What you leave empty stays as it is. Only takes that show in the list are changed. With a new roll the files move to its folder on both drives. With a new scene or take number, or as a wild track, they also get the new name on both drives (`15_T01.WAV`; with `_01` behind it if another take has that name). If the backup drive is away, they wait for it. While a take rolls the list changes at once and the files follow after STOP.
- **Handing over a drive:** Every take is read back and compared on each drive after STOP. The take list shows it under `COPIES`: `2 OK` is the same file on both drives, `1 OK` the main drive only, `NO BACKUP` a missing or damaged copy, `--` not read back yet. Then press `SAFE EJECT` for that drive in `REPORTS & DPC`: it writes the reports and lists of the open roll, reads everything back, and lets go of the drive. It says so if something is wrong or a program still has a file open there. Built-in drives cannot be ejected.
- **A backup drive that was away:** When it is back, the takes it missed are copied to it and read back by themselves, also if you connect it only after the next takes. A torn file on it is not deleted but moved to `_Replaced`. A take that no longer is what was recorded is never copied over a good one.
- **Wrap pack:** `WRAP PACK…` beside a roll in `REPORTS & DPC` puts the roll with its reports, transcripts and checksum lists into one folder `DELIVERY_S001` on any drive you choose, on request with separate mono files. Every file is read back there.
- **Third drive:** `Settings → Drive Mirroring → THIRD DRIVE`. Choose a folder on another drive and press `USE THIS FOLDER`. After each take the whole recording folder is brought up to date there and read back. The pill `3RD` at the top is green when nothing is missing. If the drive is gone, a banner says how many takes are not on it; when it is back, the copy goes on by itself. Take it out after `SAFE EJECT THIRD DRIVE`.
- **Place by timecode:** `REPORTS & DPC`. Choose the roll and the `FOLDER WITH PACK FILES`, check which file goes with which take, and press `PLACE`. The new files go into a folder of their own; the recordings are not touched. Pack files need timecode in the file (BEXT) and the sample rate of the take. If the packs run early or late, type it in under `PACK CLOCKS AHEAD BY`.
- **SD cards:** Put a card in and press `USE AS CARD 1` in `Settings → Drive Mirroring`, once. From then on it is known, whatever drive letter it gets. A pill at the top shows the time left on it. Out only after `SAFE EJECT CARD 1`: that writes the reports and checksums. If the card is full, put in the next one; takes that did not fit go there. `CARD 2` is a second set of its own.
- **Formatting a card:** `FORMAT AS CARD 1` deletes everything on it. You type the name of the card first. Built-in drives and the drives you record on are never offered.
- **Take Check:** in `PLAYBACK`, under the take. `AFTER EACH TAKE` is how it comes; `WHILE IT ROLLS` tells you a few seconds after it happens.
- **Snapshots:** in `Settings → Track Templates`. `RECALL` says what will change before it does, and `UNDO RECALL` takes it back.
- **Portable Cart Brain (Q59):** Export/import your entire cart config (hotkeys, note banks, templates, UI scale, Sun Mode) via `Settings → Appearance & Profile → resonate-profile.json`.
- **Offline Whisper Models (Q53):** Pre-download `base.en` (default) or Multilingual `base`/`small` once in `Settings → System & Models` before heading to an air-gapped set.

---

## 5. External Control Quick Reference

Everything here is in Settings, `REMOTE CONTROL`, and off as delivered. What is not connected or does not answer never holds up a take.

- **Stream Deck / Bitfocus Companion:** switch on LAN COMPANION. Commands go to `http://<this computer>:8787` with the 6-digit PIN shown there.
- **OSC (TouchOSC, QLab, Companion):** UDP port 9000, from this computer only until you switch `TAKE MESSAGES FROM THE NETWORK` on. OSC has no password. `/resonate/record`, `/stop`, `/circle`, `/false_take`, `/wild_track`, `/tone`, `/slate` and `/pl` (1 or 0), `/scene`, `/take`, `/roll`, `/notes`, and `/resonate/track/1/arm`, `/solo`, `/mute`, `/gain`, `/name`. Timecode, scene, take and state go to one address you type in.
- **MIDI keys and pedals:** choose the device, press `LEARN` beside a function, press the key. MMC record and stop work without learning.
- **Mackie Control:** faders, `REC`, `SOLO` and `MUTE` of eight tracks at a time with `BANK`, the transport keys, names and timecode on the display.
- **Footswitches on a serial port:** a switch between RTS (pin 7) or DTR (pin 4) and CTS, DSR, DCD or RI. How the pins are when it is switched on counts as "not pressed".
- **Radio mics:** Shure Axient Digital, ULX-D and SLX-D, and Sennheiser EW-DX. An EW-DX with firmware 4 or newer answers nobody as delivered: in Sennheiser's Control Cockpit, `Access`, switch `3rd party media control access` to `Legacy`. That way has no password, so keep the receivers on the cart's own network. Type in the receiver's address and choose a track for each channel. Battery, signal and mute are then at the track's meter. A red alarm comes below 15 % (or one bar, or 30 minutes), when a channel has no signal, and when the receiver is gone.
- **Not there yet:** Sound Devices A20, Wisycom, Lectrosonics, Sennheiser Spectera, and the way with a password (`Secure`) of EW-DX.
- **Your console (Mixing Station):** `SETTINGS`, `MIXING STATION`. The desktop version of Mixing Station connects the recorder to a dLive, an Avantis or another console it knows. It runs on this computer or another one on the network. There: Global settings, `API: REST / Websocket`, `Enable` on (port 8080). Here: its address. Each thing below has a switch of its own. The recorder never moves a fader, gain, mute or scene; it only switches the empty mute groups you choose as keys. With that API on, Mixing Station itself lets other devices on the network change the console, so keep it on the cart's own network.
  - **Which channel is which track:** choose the output port of the console that is wired to the recorder, and which output is input 1. The recorder then reads the patch and follows it. Tried with an offline dLive and Avantis; on other consoles, or without a port, channels count up in order from the one you type. The page lists what comes in where.
  - **Names and colours:** only tracks without a name of their own are filled; those then follow the console. `TAKE ALL NAMES` replaces typed ones as well. Nothing changes while you record.
  - **Dead line warning:** a red banner when a channel has sound on the console and nothing at all comes in on its armed track. It takes a few seconds of sound. Muted channels and channels with their fader down are left alone.
  - **Changes in the take notes:** gain, trim, 48V, pad, polarity or source of a recorded channel, changed while a take rolls, for example `CONSOLE: ANNA GAIN 30 > 36 dB AT 1:23`. The first eight are written, then how many more.
  - **Headphones follow the console:** PFL or solo on the console turns on PFL for that track here.
- **Soft keys of the console:** each needs a mute group nothing is in. On the console, set a soft key to that mute group and make the group safe from scene recalls. Here, choose the same group for `REC`, `CIRCLE`, `FALSE TAKE` or `WILD`. The key is lit while the recorder rolls, the last take is circled or false, or `WILD` is on, also when you use the computer. For `REC` one press rolls and two presses within a second stop, so a bump does not end a take; `FALSE TAKE` also needs two while it rolls. While a channel is in the group the key does nothing, and the settings say so. If the network or Mixing Station fails, a take rolls on. A talkback key of the console can hold `SLATE`.
- **Slate vs. Private Line (`PL`, Q62):** `SLATE` routes to Mix L/R + Video Village + HP; `PL` routes strictly to Boom Op IFB and is hard-blocked from ever hitting recorded tracks or Mix L/R. Choose your mic's input once under `I/O Patch → Outputs → TALKBACK MIC`; that input is never recorded. Without a mic, SLATE is a tone and PL is refused.
  - **SLATE in the file:** off as delivered. I/O Patch, `OUTPUTS`, `RECORD SLATE ON` gives your voice a track of its own. The track is named `SLATE`, armed, and loses the input it had. It has sound only while `SLATE` is open and digital silence at all other times, also in the pre-roll and in Always-Record. `PL` never gets onto it. It needs a talkback mic; the tone you get without one is not recorded.
- **SLATE on all tracks:** I/O Patch, `OUTPUTS`, `SLATE ON ALL TRACKS` lays your voice over every armed track while `SLATE` is open, with the sound of the track under it. A timecode input stays clean, and `PL` never gets onto a track.
- **SYNC BEEP:** in the mixer and the headphone panel. One beep, a frame long, onto every track and into the mix, the IFBs and the headphones, to line up a camera that started late. A timecode input stays clean. It needs no talkback mic.
- **Pinned tracks and layouts:** right-click a track, `Pin Track to Top`. `LAYOUTS` at the bottom saves the view, theme, sizes, order, hidden and pinned tracks under a name.
- **Timecode over MIDI:** click the big timecode, switch `Timecode over MIDI` on and choose the port. It replaces the LTC input.
- **Playback into the console:** `SETTINGS`, `AUDIO ENGINE`, `PLAYBACK OUTPUTS`. As delivered, takes play on the headphones and songs on the computer's default output. Both can go out of the cart's own outputs instead, for example into the console. `HW OUT` has to be on.
  - **Takes:** the mix on two outputs, or each track on its own output: a track from input 1 on the output you choose, from input 2 on the next one, and so on. If your console has the recorder's outputs patched back to the channels of the mics, that is a virtual sound check. Outputs that already carry headphones, mix, IFB or timecode are left out, and the take list says which tracks were not sent.
  - **Songs and pads:** two outputs of your choice, click and thumper with them or on an output each. A song plays on while a take rolls.
  - **Timecode of a song:** choose an output under `TIMECODE OF THE SONG (LTC)` and type the start timecode beside the song in `PLAYBACK`. The LTC follows the song, also from a cue point and at another speed. `BEAT 1 HERE`, `SNAP`, `PRE-ROLL` and the fades are beside it.
- **LTC OUT** comes back by itself after a restart. Headphones, mix and IFB wait for `HW OUT`.
