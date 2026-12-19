---
title: Patch bên thứ ba
---

# Patch tương thích Linux

Các patch source nhỏ cho pod bên thứ ba mà tổ hợp Swift toolchain Linux + SDK
không build được nguyên bản. Chúng được áp vào project checkout bởi
`scripts/apply-patches.sh <project-root>` (idempotent) — nay xcbuild tự gọi
trước mỗi lần build, nên không cần bước thủ công; project có thể đặt
`XCBUILD_AUTO_PATCH=0` để tắt. Các patch chỉ đổi input của build; ABI và hành
vi iOS không đổi.

| Patch | Áp vào | Lý do |
|---|---|---|
| `expo-notifications-unsendable-handler.patch` | `node_modules/expo-notifications` (`NotificationCenterManager.swift`) | `ExpoModulesCore` đặt `swift_version = '6.0'` nên `.swiftmodule` của nó là module Swift 6. Trên Linux, import nó từ target Swift 5 `ExpoNotifications` làm Clang importer định kiểu completion handler của `UNUserNotificationCenterDelegate` thành `@Sendable (Int) -> Void` thay vì `@Sendable (UNNotificationPresentationOptions) -> Void`, khiến hai lời gọi delegate-chaining fail. Patch bridge giá trị thô trở lại option set. Đã kiểm với Swift 6.4.3 và 6.4.4 (cả hai tái hiện hành vi importer) và Swift 6.3 (không parse được `Swift.swiftinterface` của SDK Xcode 27.3). |
| `expo-file-system-ambiguous-permission-flags.patch` | `node_modules/expo-file-system` (`Legacy/FileSystemHelpers.swift`) | ClangImporter thấy `EXFileSystemPermissionFlags` từ hai ngữ cảnh module (module map ExpoModulesCore do CocoaPods cài và import của chính pod), nên tên trơn bị `ambiguous for type lookup`. Patch dùng alias có module-qualified. |
| `expo-modules-autolinking-linux-scan.patch` | `node_modules/expo-modules-autolinking` (`build/platforms/apple/apple.js`) | `scanNativeModulesAsync` trả `null` trên mọi nền tảng không phải macOS ("The scanner is a macOS binary"), dù `expo-modules-macros` có binary scanner cho từng nền tảng, gồm Linux ELF. Các package dựa vào scan `@ExpoModule` thay vì khai báo module trong `expo-module.config.json` bị báo missing và autolinking exit 1. Patch bỏ platform guard; nhánh lỗi load scanner (warning + chỉ module khai báo) giữ nguyên. |
| `expo-updates-bspatch-extern-c.patch` | `node_modules/expo-updates` (`ios/EXUpdates/EXUpdatesBSPatch.h`) | Header khai báo hàm C mà không có guard `extern "C"`. Khi Swift import trong C++-interop mode (shim retry ladder bật cho target kéo C++ header), tham chiếu bị mangle kiểu C++ (`__Z25EXUpdatesApplyBSDiffPatch...`) không khớp định nghĩa C, link app fail undefined symbol. Patch thêm guard `extern "C"`. |

## Sửa cây

`scripts/apply-patches.sh` cũng khôi phục layout mà `Pods.xcodeproj` cũ còn
tham chiếu sau khi dependency được cài lại:

| Sửa | Lý do |
|---|---|
| `node_modules/expo-updates/ios/EXUpdates/BSPatch` → `../../vendor/bspatch` | Podspec khai `EXUpdates/BSPatch/*.{c}`, nhưng npm package mới giữ `bspatch.c` trong `vendor/bspatch`. Pods project sinh trước lần cài lại vẫn compile `ios/EXUpdates/BSPatch/bspatch.c` (không tồn tại) và fail "no such file or directory". Chạy lại `pod install` cũng sửa được; symlink khôi phục layout mà không cần sinh lại project. |
| `HERMES_CLI_PATH` trong `ios/Pods/Target Support Files/*/*.xcconfig` | CocoaPods ghi đường dẫn `hermesc` macOS (`hermesc/osx-bin/hermesc`, Mach-O) vào xcconfig của Pods, đè `HERMES_CLI_PATH` từ environment (build setting thắng). npm package `hermes-compiler` có binary Linux tĩnh bên cạnh, nên bước sửa đổi giá trị xcconfig thành `linux64-bin/hermesc` khi binary đó tồn tại. Đã kiểm: `hermesc` Linux compile Metro bundle ra `.hbc` 16 MB. |
