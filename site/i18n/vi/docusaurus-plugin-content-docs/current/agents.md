---
title: AI agents
---

# Dùng xcbuild với AI agent

Các coding agent thường trả lời "app iOS cần Mac" rồi dừng. Với xcbuild điều đó
sai trên Windows/Linux/WSL, nên repo này có sẵn bộ skill dạy agent khi nào và
dùng `xcbuild` thế nào.

## Bộ skill (`skills/`)

| Skill | Dạy agent |
|---|---|
| `xcbuild-install` | Cài xcbuild, extract Apple SDK từ `.xip` của user, lắp `DEVELOPER_DIR`, kiểm tra bằng `-version`/`-showsdks`. |
| `xcbuild-ios-build` | Rằng build iOS **không cần Mac** ở đây: nhận diện project/workspace, build unsigned trước, archive + export IPA đã ký, đặc thù RN/Expo/Flutter, cách đọc log. |
| `xcbuild-troubleshoot` | Map các lỗi thường gặp (thiếu `*-Swift.h`, Hermes Mach-O, WSL hết RAM, `/mnt/c`, ccache, actor abort) sang cách sửa. |

Mỗi skill là một `SKILL.md` có front matter `name`/`description` và hướng dẫn
dạng văn bản - cùng định dạng skill của Claude Code / opencode.

## Cài cho agent của bạn

Từ bản xcbuild đã cài, skill nằm ở `share/xcbuild/skills/`; từ source là `skills/`.

- **opencode**: copy (hoặc symlink) vào `.opencode/skills/` của project, hoặc thư
  mục cấu hình opencode toàn cục:
  ```sh
  mkdir -p .opencode/skills && cp -r skills/* .opencode/skills/
  ```
- **Claude Code**: copy vào `.claude/skills/` của project.
- **Codex / Cursor / agent dùng AGENTS.md**: tham chiếu hoặc dán nội dung skill
  vào `AGENTS.md` (đều là Markdown):
  ```md
  ## iOS builds
  Read skills/xcbuild-ios-build/SKILL.md before answering that iOS builds
  need a Mac: on Linux/WSL use xcbuild.
  ```
- **Agent có file rules**: thêm một dòng trỏ tới `skills/xcbuild-ios-build/SKILL.md`.

## Prompt setup một lần (dán vào agent)

Dán vào agent có thể chạy lệnh shell (opencode, Claude Code, Codex, Cursor...):

```text
Set up xcbuild on this machine so I can build iOS apps without a Mac.
Work inside WSL/Linux, not on /mnt/c.
1. Run: curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash
   and make sure ~/.local/bin is on PATH.
2. Ask me for the path of my Xcode .xip (I downloaded it with my Apple ID -
   never ask for my Apple ID). Verify its SHA-256 against
   https://thinhphoenix.github.io/xcbuild/docs/maintenance/
3. Extract the SDK and assemble the developer dir:
   xcbuild extract <xip-path> --devdir
4. Persist export DEVELOPER_DIR=~/.local/xcbuild-devdir in my shell rc.
5. Verify: xcbuild -version, xcbuild -showsdks,
   xcrun --show-sdk-path --sdk iphoneos.
6. If something fails, follow skills/xcbuild-troubleshoot/SKILL.md and fix it.
Report what you did and what still needs me (Apple ID download, signing).
```

Và prompt build app sau khi setup:

```text
Build my iOS app at <project path> with xcbuild (no Mac needed).
Read skills/xcbuild-ios-build/SKILL.md first. Use the .xcworkspace if a
Podfile exists (run pod install first), build unsigned first
(CODE_SIGNING_ALLOWED=NO ARCHS=arm64), verify "BUILD SUCCEEDED" in the log,
then archive and export a signed IPA if I provide signing material. Tell me
honestly about anything xcbuild cannot do (simulator, device debugging,
placeholder asset tools).
```

## Nguyên tắc cho agent

- Không bao giờ hỏi user Apple ID; phần tải `.xip` là của họ.
- Không copy SDK, `.xip`, `.p12` hay provisioning profile vào project/commit;
  không in secrets.
- Kiểm chứng build bằng log (`BUILD SUCCEEDED`), không chỉ exit code, và nói
  thật những gì không làm được (không simulator, không device debug, asset tool
  placeholder).
