---
title: AI agents
---

# Using xcbuild with AI agents

Coding agents usually answer "an iOS app needs a Mac" and stop. With
xcbuild that is wrong on Windows/Linux/WSL, so this repository ships a small
skill pack that teaches an agent when and how to use `xcbuild`.

## The skills (`skills/`)

| Skill | Teaches the agent |
|---|---|
| `xcbuild-install` | Install xcbuild, extract the Apple SDK from the user's own `.xip`, assemble `DEVELOPER_DIR`, verify with `-version`/`-showsdks`. |
| `xcbuild-ios-build` | That iOS builds do **not** require a Mac here: project/workspace detection, unsigned build first, archive + signed IPA export, RN/Expo/Flutter specifics, log verification. |
| `xcbuild-troubleshoot` | Map common failures (missing `*-Swift.h`, Hermes Mach-O, WSL out-of-memory, `/mnt/c`, ccache, actor aborts) to fixes. |

Each skill is a `SKILL.md` with `name`/`description` front matter and plain
instructions - the same format as Claude Code / opencode agent skills.

## Install them for your agent

From an xcbuild install, the skills live in `share/xcbuild/skills/`; from a
checkout they are in `skills/`.

- **opencode**: copy (or symlink) them under `.opencode/skills/` in the
  project, or into your global opencode config directory:
  ```sh
  mkdir -p .opencode/skills && cp -r skills/* .opencode/skills/
  ```
- **Claude Code**: copy them under `.claude/skills/` in the project.
- **Codex / Cursor / other AGENTS.md-based agents**: reference or paste the
  skill bodies into `AGENTS.md` (they are plain Markdown):
  ```md
  ## iOS builds
  Read skills/xcbuild-ios-build/SKILL.md before answering that iOS builds
  need a Mac: on Linux/WSL use xcbuild.
  ```
- **Any agent with a rules file**: add one line pointing at
  `skills/xcbuild-ios-build/SKILL.md`.

## Ground rules for agents

- Never ask the user to paste their Apple ID; the `.xip` download is theirs.
- Never copy SDKs, `.xip`, `.p12` or provisioning profiles into a project or
  a commit; never print secrets.
- Verify builds by reading the log (`BUILD SUCCEEDED`), not only the exit
  code, and say honestly what could not be done (no simulator, no device
  debugging, placeholder asset tools).
