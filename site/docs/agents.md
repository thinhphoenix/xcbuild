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

## One-shot setup prompt (copy into your agent)

Paste this into an agent that can run shell commands (opencode, Claude Code,
Codex, Cursor...):

```text
Set up xcbuild on this machine so I can build iOS apps without a Mac.

1. Detect the environment: WSL2/Linux is preferred; on Windows the launcher
   runs inside WSL. Work inside the WSL filesystem, not on /mnt/c.
2. Linux/WSL: run  curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash
   and make sure ~/.local/bin is on PATH (fallback URL if the site is down:
   https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scripts/install.sh).
3. Ask me for the path of my Xcode .xip - I downloaded it myself with my
   Apple ID. Never ask for my Apple ID or download Xcode for me. Verify its
   SHA-256 against https://thinhphoenix.github.io/xcbuild/docs/maintenance/
4. Extract the SDK and assemble the developer dir:
   ~/.local/xcbuild/bin/sdk-extract <xip-path> ~/.local/xcbuild-sdk
   bash ~/.local/xcbuild/share/xcbuild/tools/toolchain-shim/assemble-devdir.sh \
     ~/.local/xcbuild-sdk ~/.local/xcbuild-devdir \
     ~/.local/xcbuild/share/xcbuild ~/.local/xcbuild/bin/shim/toolchain-shim
5. Persist  export DEVELOPER_DIR=~/.local/xcbuild-devdir  in my shell rc file.
6. Verify: xcbuild -version, xcbuild -showsdks,
   xcrun --show-sdk-path --sdk iphoneos.
7. If a step fails, use skills/xcbuild-troubleshoot/SKILL.md (or
   https://thinhphoenix.github.io/xcbuild/docs/troubleshooting/) and fix it
   before continuing.
Report what you did and what still needs me (Apple ID download, signing
certificate/provisioning profile).
```

And to build a project once it is set up:

```text
Build my iOS app at <project path> with xcbuild (no Mac needed).
Read skills/xcbuild-ios-build/SKILL.md first. Use the .xcworkspace if a
Podfile exists (run pod install first), build unsigned first
(CODE_SIGNING_ALLOWED=NO ARCHS=arm64), verify "BUILD SUCCEEDED" in the log,
then archive and export a signed IPA if I provide signing material. Tell me
honestly about anything xcbuild cannot do (simulator, device debugging,
placeholder asset tools).
```

## Ground rules for agents

- Never ask the user to paste their Apple ID; the `.xip` download is theirs.
- Never copy SDKs, `.xip`, `.p12` or provisioning profiles into a project or
  a commit; never print secrets.
- Verify builds by reading the log (`BUILD SUCCEEDED`), not only the exit
  code, and say honestly what could not be done (no simulator, no device
  debugging, placeholder asset tools).
