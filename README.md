# Resonate Recorder

**A free multitrack recorder for production sound carts.** It records up to 64 tracks to two drives at once, reads every take back to check it after you cut, and keeps rolling if its window crashes. Built by a working sound mixer, for Windows, Linux and macOS.

**[Download the latest test build](https://github.com/MalcolmWegg/resonate-recorder/releases)** · [Your first roll in 30 seconds](docs/CART_QUICK_START.md) · [What is tested, and what is not](#status)

![A take rolling: twelve tracks, locked timecode, radio mic batteries, and the script following the actors](docs/screenshots/cart-view.png)

- **No subscription, no account, no telemetry.** Free on paid jobs too.
- **Works offline.** Script follow and transcripts run on your cart, after a one-time download. Your audio and scripts never leave it.
- **Standard files.** Broadcast WAV with iXML, plus PDF, CSV, ALE and REAPER reports.

---

## Never lose a take

- **Two drives at once.** After STOP, every take is read back from both drives and compared. The take list shows `2 OK` when both copies are the same.
- **A backup drive that drops out catches up.** Pull it in the middle of a take and the main drive keeps rolling. When it comes back, the takes it missed are copied and checked by themselves.
- **A crash does not cost you the take.** The file header is kept up to date while you roll. After a crash or a power cut, the app repairs the take and puts it back in the list. If it crashed in the middle of a take, it rolls again by itself.
- **Pre-roll.** The take starts a few seconds before you pressed REC (5 by default), with a marker in the file at the exact spot.
- **Save the last minute.** Not rolling when something good happened? `SAVE LAST` writes it from memory. Always-Record keeps going back further.
- **It tells you.** Lost sound, a drive that has gone, timecode that jumped or a low battery shows on screen, in words.

![The take list: both copies checked, circled and wild takes, and notes](docs/screenshots/take-list.png)

## Timecode

- Reads and generates LTC at 23.976, 24, 25, 29.97 DF, 29.97 NDF and 30 fps.
- Follow LTC, jam once, time of day, free run or record run, with user bits.
- If the timecode drops out in the middle of a take, the clock keeps counting from the last good frame.
- **Auto-Roll:** starts when the camera's timecode starts, pre-roll included, and stops two seconds after it stops.

## A script that follows the actors

![The script page following the dialogue word by word during a take](docs/screenshots/script-follow.png)

- Load your sides as a PDF, Final Draft, Fountain or plain text. Watermarks, cover pages and call sheets are left out. Scanned PDFs without text can't be read.
- **Auto-follow listens to the mix** and highlights the line being spoken. Pickups and "back to one" land on the right line without anyone punching in cues.
- Each line shows its track number, and the cart marks who is talking and who is next.
- After each take you get a transcript with timestamps. Search the take list for what was said.
- Send the live script to the boom op's phone or tablet over the cart's network.

## Mix and monitor

![The mixer during a take, with IFB sends, automix and timecode output](docs/screenshots/mixer-view.png)

- Faders, pan, low cut, phase and gain for every track, with a Dugan-style automixer for the lavs.
- **Snapshots** for Cast A, Cast B or the second unit: names, inputs, trims, faders and sends. **RECALL SAFE** keeps the tracks and settings you don't want touched.
- Two IFB sends, plus solo and PFL to headphones.
- **SLATE** goes to the mix, and to a track of its own if you want it. **PRIVATE LINE** goes to the boom op only and never gets into a recording.
- Battery, signal and mute from Shure Axient Digital, ULX-D and SLX-D and Sennheiser EW-DX (from firmware 4 with its access set to `Legacy`), right beside the meters.

## Hand over the roll

![Roll delivery: checksums on both drives, wrap pack and safe eject, below the spectrum analyser](docs/screenshots/reports-dpc.png)

- **NEW ROLL** closes the roll and writes the PDF, CSV, ALE and REAPER reports with `.mhl` and `.sha256` checksum lists to every drive.
- **SD CARDS.** Two sets of cards, one for the DIT and one for you. Every take is copied after STOP, or already while it rolls, and read back. A card is used only after you said so once. A take that doesn't fit goes whole onto the next card. Format, test and eject the cards in the app.
- **WRAP PACK** puts the takes, reports, transcripts and checksums into one folder for post, with separate mono files if they want them.
- **A third drive** can hold a full copy of the recording folder. Each take is copied after STOP and read back.
- **PLACE BY TIMECODE** puts the files of body packs beside the takes they belong to, in new files. The recordings stay as they are.
- **SAFE EJECT** reads everything back before it lets go of the drive.
- **TAKE CHECK** listens to each take for clips, dropouts, rumble, mains hum and a mic with reversed polarity. Tap a find to hear it. It can also listen while the take rolls, a few seconds behind.
- Fix scene, roll, notes, flags or track names on several takes at once. The files change with the list, and the sound in them stays the same to the sample.

## Playback on set

![Song playback with cue points, tempo and sample pads](docs/screenshots/playback-view.png)

- Play songs with nine cue points, A-B loop, varispeed and automatic tempo. Songs and sample pads are there again after a restart.
- Each song can have its own timecode, sent as LTC on an output of its own, with varispeed too. Beat grid, pre-roll and fades.
- 50 Hz thumper, click and eight sample pads.
- Takes and songs can go out of the cart's own outputs into your console: the mix on two outputs, or each mic on its own.

## Fits your cart

![Daylight mode while recording](docs/screenshots/sun-mode.png)

- Pin the tracks you need to the top, and save how the screen looks under a name.
- **SUN** switches to high contrast for exteriors.
- Roll, stop, circle, false take and wild with soft keys of your console, by way of Mixing Station.
- Control it from a Stream Deck, OSC, MIDI, Mackie Control or a footswitch.
- Works with your console through the desktop version of Mixing Station (tried with an offline dLive and Avantis): track names, colours and patch, a warning when a line is dead, and gain or 48V changes written in the notes of the take.
- The Windows installers have ASIO built in. If the driver crashes in the middle of a take, the app restarts it, the take goes on, and the gap is filled and reported.
- On Windows, **FIND WHAT STUTTERS** names the driver that is holding your computer up.
- **STRICT NDA MODE** keeps track names, patch, script notes, songs and sample pads on the recording drive and off the computer.

---

## Status

**Version 0.4.0 is a test build. Don't make it your only recorder on a paid day yet.**

| | |
| :--- | :--- |
| **Tested** | The real app on Windows 11 and Linux, in virtual machines with virtual sound cards. Longest take on Linux: 8 hours to two drives, a third drive and a card, 0 samples lost. The same take on Windows lost sound while its drive was overloaded. We fixed what caused it, and are running the 8 hours again. In the middle of takes we have killed the app's window, pulled drives and crashed audio drivers. |
| **Not tested yet** | A real audio interface, a real timecode box, Dante Virtual Soundcard, and macOS. |

Version 1.0 comes only after I have [tested it extensively myself](docs/WINDOWS_FIELD_TEST_CHECKLIST.md), on real gear. Those tests start in January 2027. If you try it on yours, [tell us how it went](https://github.com/MalcolmWegg/resonate-recorder/issues).

### Planned

These are not in the app yet:

- More than 64 tracks
- Two ASIO devices at once
- Cloud upload
- Timecode over Bluetooth
- Radio mic status from Sound Devices A20, Wisycom, Lectrosonics and Sennheiser Spectera

---

## Under the hood

Rust, with a Tauri and React interface.

- **Files:** polyphonic Broadcast WAV (separate mono files in the wrap pack), RF64 for long takes, 16 or 24 bit or 32-bit float, up to 192 kHz. BEXT v2 and iXML with track names, checked with `mediainfo` and `ffprobe`.
- **Audio:** the recording callback never waits for a lock or asks for memory. Reports, transcripts and copies wait while you roll.
- **Speech:** sherpa-onnx follows the script (a one-time download of about 60 MB) and Whisper writes the transcripts, both at low priority.

More: [ASIO and Dante guide](docs/ASIO_BUILD_GUIDE.md) · [Reliability](docs/RELIABILITY_AND_DPC.md) · [File format](docs/BWF_IXML_SPEC.md) · [Full specification](SPEC.md) · [Contributing](CONTRIBUTING.md)

### Build it yourself

```bash
# Desktop app
cd apps/desktop && npm ci && npx @tauri-apps/cli@2 build

# All checks: format, clippy, tests, Windows cross-compile
./scripts/check-quality.sh
```

---

## Built by a working sound mixer

Made by **Malcolm** at **[Resonate Productions](https://resonateproductions.ca)**, because you shouldn't need a subscription to run a reliable recorder on your own cart.

Also from me: **[TrueKeep](https://truekeepinvoice.com)**, invoicing and time cards for freelance film and AV crew.

### Made with AI, and open about it

This project was built with AI coding tools, but not from one prompt. A working mixer has directed it through more than 200 prompts and rounds of feedback, and answered [113 design questions](docs/DECISIONS_Q1_Q30.md) about how a sound cart should behave.

So far, 220 faults have been found, fixed and [written up in public](REPORT.md). More than 1,000 automated tests check the code. The longest test take ran 8 hours with 0 samples lost, on a Linux virtual machine; the same take on Windows found two of those faults and is being run again.

**Not tested yet:** a real audio interface, a real timecode box, Dante Virtual Soundcard and macOS.

It is open source so that Rust, audio and Tauri developers and other mixers can check it, challenge it and make it better. Issues, reviews, field tests and pull requests are welcome, under the same [written rules](CONTRIBUTING.md).

## License

- **Free for sound mixers**, including on paid commercial work, under the [GNU AGPLv3](LICENSE).
- **Companies** that want to build it into a closed product, or need support, can buy a [commercial license](COMMERCIAL-LICENSE.md).

The Windows installers contain Steinberg's ASIO SDK, used under the GPLv3 ([details](docs/ASIO_BUILD_GUIDE.md)). ASIO is a trademark and software of Steinberg Media Technologies GmbH.

<sub>The photos show the real 0.2.0 app on Linux. The show, *Low Tide*, is made up, the sound is played in from files, and the radio mic receivers are simulated.</sub>
