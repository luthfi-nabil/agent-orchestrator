# Reviewer (round 3) 2026-11-19b

Model: Anthropic Opus 5.5. Temp `reviewer-opus-round-3`.

## Done
- I reviewed the working tree against commit `0791ac9`, excluding the model UI. I read the code only: no build, no run,
  no code changes.
- Output: `app/docs/review-2026-11-19b.md`.
- Verdict: **APPROVE WITH FIXES**.

## Must fix (owner: Backend Developer)
- MF-1: `RestartAgent("lead")` runs `apply_lead_defaults`, which overwrites an orchestrator model the user just set in
  the edit dialog (`floor.rs:601-606`, `lead_model.rs:57`).
- MF-2: the startup auto-answer presses Enter after Down without checking the cursor row, so a dropped Down confirms
  "No, exit" (`runtime.rs:155-195`).
- MF-3: startup dialogs are still answered after the agent is ready (within 180 s), and the generic trust marker
  searches the whole screen (`runtime.rs:146`, `provider_screen.rs:265`).

## Later
16 items (L-1 to L-16): trust backup ordering, UNC keys, growth of `.claude.json`, false banner matches, mismatch
dedupe, the uncapped `agy-cli.log`, wheel turns sent as keys to an unfocused terminal, window filters on the global
listeners, the F21.5 badge wording, the outdated Sonnet 4.6 rule, and file-size debt.

## Next
The Backend Developer fixes MF-1 to MF-3. The Tester then re-runs the provider_screen, runtime and lead_model tests.
A short re-review of those three items follows.
