# Spike M9-B08: where each provider reads skills

Backend Developer (worker-m9-backend), 2026-11-17. Windows 11, CLIs run from PowerShell or Git Bash, no pseudo-terminal needed (print mode). Marker method of run R4.1: a skill whose body holds a word that exists nowhere else (`QUAGGA-7731-M9`); the agent is asked to use the skill and repeat the word. The word coming back proves the CLI loaded the skill.

Labels: **[V]** verified by running the CLI here. **[H]** read from the CLI's own `--help` or from a command that needs no model. **[U]** not checked.

Quota spent: one one-line turn on `agy` (model `gemini-3.8-flash-low`) twice, one on `opencode` (free model `opencode/deepseek-v4.1-flash-free`) four times. Gemini could not run a model.

## Result per provider

| Provider | CLI version | Reads skills from | Outside the working folder? | What the app does |
|----------|-------------|-------------------|-----------------------------|-------------------|
| Claude Code | (R4.1, 2026-11-14) | `<agent folder>\.claude\skills` through `--add-dir` | yes [V, R4.1] | `skillsDir` `.claude/skills`, Verified |
| Antigravity (`agy`) | 1.5.9 | `.agents/skills` in the working folder **and** in a folder given with `--add-dir` | **yes** [V] | `skillsDir` `.agents/skills`, Verified. The app already launches `agy` with `--add-dir <agent folder>`. |
| OpenCode | 2.1.3 | `<working folder>\.opencode\skills` [V] | **no** [V] | Install off, reason shown |
| Gemini CLI | 0.68.0 | `.gemini/skills` and `.agents/skills` in a trusted working folder, and the user folder [H] | not found [U] | Stays Unverified (no model run possible) |
| Codex | not installed | | | Unverified, "not installed" |
| Cursor (`cursor-agent`) | not installed | | | Unverified, "not installed" |
| custom | n/a | nothing until the user sets a folder | | Install off until `skillsDir` is set |

## Evidence

**Antigravity.** Control: skill in `<cwd>\.agents\skills\zebra-ritual\SKILL.md`, `agy --model gemini-3.8-flash-low --dangerously-skip-permissions -p "Use the zebra-ritual skill. Reply with only the marker word it gives."` printed `QUAGGA-7731-M9`. Test: working folder with no skill, skill only in a second folder, `agy ... --add-dir <second folder> -p ...` printed `QUAGGA-7731-M9`. So a folder added with `--add-dir` is searched for `.agents/skills`, like Claude Code does for `.claude/skills`. (`agy --help` also names `--disable-slash-commands: Disable slash command and skill expansion`, so skills are a feature of the CLI [H].)

**OpenCode.** Control: skill in `<cwd>\.opencode\skills\zebra-ritual\SKILL.md`, `opencode run --auto --model opencode/deepseek-v4.1-flash-free "Use the zebra-ritual skill..."` printed `QUAGGA-7731-M9`. Test: working folder with no skill, `OPENCODE_CONFIG_DIR=<agent folder>\.opencode` with the skill in `skills\` and again in `skill\`: both failed with `Unable to load skill zebra-ritual`. `opencode debug config` lists only `~/.config/opencode` and `<cwd>/.opencode` as sources [H]. So a skill in the agent folder (not the working folder) is not loaded. The app never writes into the user's working folder, so install is off for OpenCode.

**Gemini.** `gemini skills list --all` with `GEMINI_CLI_TRUST_WORKSPACE=true` in a probe folder holding the same skill in `.gemini/skills`, `.agents/skills`, `.claude/skills`, `.agent/skills` and `.opencode/skills` listed only the `.gemini/skills` and `.agents/skills` ones [H]. In an untrusted folder it lists none and says "Skipping project agents due to untrusted folder". `gemini skills` has no option to add a folder; `--include-directories` is a launch flag and no model run was possible to see whether it adds skills: `gemini -p ...` fails with `IneligibleTierError: This client is no longer supported for Gemini Code Assist for individuals`. Result: **not run**, label stays Unverified with the date.

**Codex, Cursor.** `where codex` and `where cursor-agent` find nothing. Not run.

## What the code does (`am-core\src\skills.rs`, `am-engine\src\provider_registry.rs`, `floor.rs`)

- `skills::plan_for(provider, override)` returns the folder inside the agent folder, the support (`Verified`, `Unverified`, `NotLoaded`) and a note with the version and date. The table above is the data.
- `ProviderSetting.skills_dir` (`skillsDir` in `app.json`) overrides the folder; the support is then `Unverified` (the user, not a run, chose it). Editable on the Providers screen (M9-F06).
- `SkillsView` carries `dir`, `install_allowed` and `note`. Install is refused with a `skills.install` error when `install_allowed` is false. Skills already in the old folder stay listed and can be removed.
- Skills an earlier build stored in `.claude\skills` of an `agy` agent are moved once to `.agents\skills` (a `skills` log event `move`). The `.claude\skills` store is still used by Claude Code and by the unverified providers.
- A re-check after a CLI update is one run of the marker method above.

## Not verified in version 1

Gemini CLI skills (account refused), Codex and Cursor (not installed). The user guide says so per provider.
