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

### [OPEN] Q-20261223-01 — What PRE / PST on a mixer strip does
- **Milestone / Crate:** Hardening (`apps/desktop`, output mixer)
- **Context:** The button existed without a function and was labelled "ISO Pre-Fader vs Post-Fader". Recorded tracks are always raw (Q48, Q50), so it cannot be about the recording.
- **Options:**
  1. **(Recommended)** It sets where IFB 1 and IFB 2 take this track: `PST` follows the fader, `PRE` ignores it. MUTE cuts both.
  2. Per strip: which level its meter shows, instead of the one global PRE/POST button of Q50.
- **Temporary Action Taken:** Option 1, with `PST` as the default because that is what the IFB feeds did before.

### [OPEN] Q-20261223-02 — Programme level under the private line
- **Milestone / Crate:** Hardening (`apps/desktop`, output mixer)
- **Context:** Q62 says where PRIVATE LINE goes, not what happens to the sound the boom op is listening to.
- **Options:**
  1. **(Recommended)** Turn it down by 20 dB while the line is open, as SLATE does.
  2. Leave it at full level and add the voice on top.
- **Temporary Action Taken:** Option 1.
