---
title: Bắt đầu
---

# Bắt đầu

Đây là đường ngắn nhất từ WSL mới cài tới app iOS đã build. Bản dài đầy đủ ở
[Cài đặt WSL](./wsl-setup.md).

## 1. Cài xcbuild

Trong WSL/Linux (đây là toolchain thật):

```sh
curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash
```

Cài vào `~/.local/xcbuild` và link `xcbuild`, `xcodebuild`, `xcrun` vào
`~/.local/bin` (nhớ thêm vào `PATH`).

Trên Windows chỉ thêm launcher Scoop (nó chuyển lệnh vào WSL, mặc định Arch;
đặt `XCBUILD_WSL_DISTRO` nếu dùng distro khác). Chạy trong PowerShell **sau khi**
đã cài phần Linux ở trên:

```powershell
irm https://xcbuild.chila.io.vn/install.ps1 | iex
```

(hoặc `scoop install https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scoop/xcbuild.json`
nếu không truy cập được docs site)

Launcher chỉ cài một lần; cập nhật phần Linux bằng lệnh `curl` ở trên.

## 2. Cung cấp Apple SDK

Apple không cho phân phối lại Xcode, nên bạn tự tải `.xip` đã pin bằng Apple ID
(xem [bảng pin](./maintenance.md#phiên-bản-đã-pin)) rồi extract:

```sh
xcbuild extract ~/Downloads/Xcode_27.3_Release_Candidate.xip --devdir
export DEVELOPER_DIR=~/.local/xcbuild-devdir
```

`sdk-extract` extract vào `~/.local/xcbuild-sdk` và `--devdir` lắp shim
developer dir (mặc định `~/.local/xcbuild-devdir`) trong cùng một bước.

## 3. Kiểm tra môi trường

```sh
xcbuild -version        # Xcode 27.3 / Build version 27C47
xcbuild -showsdks       # liệt kê SDK đã extract
xcrun --show-sdk-path --sdk iphoneos
```

## 4. Build

Build trong filesystem WSL, không build trên `/mnt/c`:

```sh
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Debug CODE_SIGNING_ALLOWED=NO ARCHS=arm64
```

Sản phẩm nằm ở `~/Library/Developer/Xcode/DerivedData/<Name>-<hash>/Build/Products/`.

## 5. Archive và export IPA đã ký

```sh
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Release archive -archivePath ~/Archives/Example
xcbuild -exportArchive -archivePath ~/Archives/Example \
  -exportPath ~/Export -exportOptionsPlist ExportOptions.plist
```

Xem [Ký ứng dụng](./signing.md) cho các tuỳ chọn chứng chỉ và profile.

## Đi đâu tiếp

- [Tham chiếu CLI](./cli.md) — action, tuỳ chọn truy vấn, biến môi trường.
- [FAQ](./faq.md) và [Xử lý sự cố](./troubleshooting.md).
- [Giới hạn và bảo trì](./maintenance.md) — những gì chưa được implement.
