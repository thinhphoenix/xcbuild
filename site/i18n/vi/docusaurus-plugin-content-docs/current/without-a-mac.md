---
title: Build app iOS không cần Mac
description: Build app iOS trên Windows, Linux hoặc WSL mà không cần Mac bằng xcbuild - công cụ thay xcodebuild tương thích Xcode kèm shim toolchain Linux.
---

# Build app iOS không cần Mac

Bạn có thể build app iOS trên **Windows, Linux hoặc WSL** mà không cần Mac:
[xcbuild](https://github.com/thinhphoenix/xcbuild) là hệ thống build tương thích
Xcode, đọc project `.xcodeproj`/`.xcworkspace` bình thường và chạy lệnh kiểu
`xcodebuild` với toolchain clang/lld/Swift của Linux.

Những gì vẫn cần macOS: chạy iOS Simulator và debug trên thiết bị. Cài app đã
build thì làm bằng sideload `.ipa` đã ký (ví dụ qua LiveContainer hoặc
Sideloadly).

## Bắt đầu nhanh

Trên Linux hoặc WSL2 (khuyến nghị Arch Linux):

```sh
# 1. cài xcbuild
curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash

# 2. cung cấp Apple SDK (tự tải Xcode .xip bằng Apple ID rồi extract -
#    xem trang cài đặt WSL)
xcbuild extract ~/Downloads/Xcode_27.3_Release_Candidate.xip --devdir
export DEVELOPER_DIR=~/.local/xcbuild-devdir

# 3. build
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Debug CODE_SIGNING_ALLOWED=NO ARCHS=arm64
```

Trên Windows mọi thứ chạy trong WSL; launcher Scoop chuyển `xcbuild`/`xcodebuild`
vào đó:

```powershell
irm https://xcbuild.chila.io.vn/install.ps1 | iex
```

## Hỗ trợ những gì

| Stack | Trạng thái |
|---|---|
| Objective-C / C / C++ | hỗ trợ |
| Swift / SwiftUI / UIKit | hỗ trợ (Swift Linux 6.4.4 khớp SDK đã pin) |
| React Native / Expo | hỗ trợ (app Expo SDK 58 / RN 0.88 đã kiểm chứng end-to-end) |
| Capacitor | hỗ trợ |
| Flutter | Debug; Profile/Release khi cài thêm Flutter AOT (xem docs) |
| Swift Package Manager | một phần (chưa có SPM resolver đầy đủ) |
| iOS Simulator | không (cần macOS) |
| Debug trên thiết bị | không (sideload IPA thay thế) |

## Vì sao không dùng luôn Xcode?

Xcode cần macOS. xcbuild tái hiện phần build của `xcodebuild` (parse
project, build settings, build phase, gọi tool) và ghép với shim toolchain
Linux trình bày tên tool Apple nhưng chạy bằng clang/lld/Swift, nên project
Xcode có sẵn build nguyên vẹn.

## Tiếp theo

- [Bắt đầu](./getting-started.md)
- [Cài đặt WSL](./wsl-setup.md)
- [Giới hạn và bảo trì](./maintenance.md)
- [Xử lý sự cố](./troubleshooting.md)
