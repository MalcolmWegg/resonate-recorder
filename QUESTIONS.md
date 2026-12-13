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

*(No open questions yet.)*
