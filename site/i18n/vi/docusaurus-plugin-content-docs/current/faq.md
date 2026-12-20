---
title: FAQ
description: "Các câu hỏi thường gặp khi build app iOS không cần Mac trên Windows, Linux hoặc WSL bằng xcbuild."
---

# FAQ

## Có build app iOS trên Windows mà không cần Mac được không?

Được, với xcbuild trong WSL2. xcbuild là hệ thống build tương thích Xcode thay
`xcodebuild`, nên `.xcodeproj`/`.xcworkspace` có sẵn build được trên Linux/WSL.
Chỉ iOS Simulator và debug trên thiết bị mới cần macOS; cài app bằng cách
sideload IPA đã ký.

## xcbuild có chạy trên Linux không?

Có. Nó được phát triển trên WSL2 với Arch Linux, và chạy trên mọi distro Linux có
clang, lld, CMake, Ninja và Rust toolchain. Build trong filesystem Linux, không
trên `/mnt/c`.

## Có cần cài Xcode không?

Không cần cài Xcode và không cần Mac. Bạn tải Xcode `.xip` bằng Apple ID một
lần, rồi SDK extractor của xcbuild lấy header, stub `.tbd` và spec ra. Apple
không cho phân phối lại SDK nên bạn phải tự tải.

## Hỗ trợ loại project nào?

Objective-C, C và C++, Swift/SwiftUI/UIKit, React Native và Expo (app Expo SDK
58 / RN 0.88 đã kiểm chứng end-to-end), Capacitor, và Flutter (Debug; Profile/
Release khi cài thêm Flutter AOT). Hỗ trợ Swift Package Manager còn hạn chế,
project thuần SPM chưa được hỗ trợ đầy đủ.

## Có ký app và tạo IPA không?

Có. xcbuild archive và export `.ipa` đã ký: ad-hoc hoặc bằng chứng chỉ `.p12`
và provisioning profile qua biến môi trường hay `ExportOptions.plist`. Phần
`codesign` viết bằng Rust xử lý entitlements, chữ ký CMS và CodeResources.

## xcbuild có miễn phí không?

Có, mã nguồn mở theo giấy phép BSD, là bản fork của xcbuild của Facebook.

## Có chạy iOS Simulator không?

Không. iOS Simulator cần macOS. xcbuild build cho SDK thiết bị; bạn xem được SDK
simulator bằng `-showsdks` nhưng không có run/test trên simulator.

## Cài xcbuild thế nào?

Linux/WSL: `curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash`.
Windows (launcher Scoop, sau khi cài phần Linux): `irm https://xcbuild.chila.io.vn/install.ps1 | iex`.
