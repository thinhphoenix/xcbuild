---
title: Tổng quan
---

# xcbuild cho Linux (build iOS không cần Mac)

Hệ thống build tương thích Xcode để **build dự án iOS trên Linux/WSL2** —
`.xcodeproj`/`.xcworkspace` ra `.app` chưa ký, rồi `.ipa` đã ký, hỗ trợ ObjC,
Swift, Capacitor, React Native và Flutter (Debug).

Đây là bản fork của [xcbuild](https://github.com/facebook/xcbuild) của Facebook
(snapshot C++ năm 2019), được mở rộng với toolchain shim viết bằng Rust và
SDK extractor để toàn bộ luồng chạy trên Linux: các binary Mach-O trong SDK
không bao giờ thực thi ở đây — clang/lld/Swift của Linux dùng header SDK Apple
đã extract, các stub `.tbd` và spec thông qua một `DEVELOPER_DIR` shim.

**Trạng thái: tất cả phase đã hoàn tất (44/44 task).** Ma trận acceptance
(`scripts/acceptance.sh --clean`) build mọi mẫu đã pin — HelloObjC, HelloSwift,
Capacitor, React Native, Flutter — không ký, archive, export `.ipa` đã ký và
kiểm tra chữ ký. Chi tiết: [`TODO.md`](https://github.com/thinhphoenix/xcbuild/blob/master/TODO.md).

## Cài đặt

Cần hai thứ: (1) binary `xcbuild` + toolchain shim Linux (cài bằng lệnh
một dòng bên dưới), và (2) SDK Apple do bạn tự tải về — Apple không cho phép
phân phối lại Xcode. Mọi thứ chạy trong WSL2 (khuyến nghị Arch Linux); hãy
build trong filesystem của WSL, không build trên `/mnt/c`.

### Linux / WSL2

**1. Cài các gói hệ thống** (chỉ cần khi build từ source; release tarball chỉ
cần `curl` + `tar`):

```sh
sudo pacman -S --needed base-devel cmake ninja git clang lld llvm \
  libpng libxml2 zlib pkgconf openssl ruby
rustup default stable   # Rust: builds the shim + SDK extractor
```

**2. Cài xcbuild:**

```sh
curl -fsSL https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scripts/install.sh | bash
```

Lệnh này tải release tarball nếu có (không thì clone và build từ source),
cài vào `~/.local/xcbuild` và link `xcbuild`, `xcodebuild`, `xcrun` vào
`~/.local/bin`. Hãy chắc `~/.local/bin` nằm trong `PATH` (installer sẽ cảnh
báo nếu không).

**3. Tải Xcode và extract SDK.** Đăng nhập bằng Apple ID tại
<https://developer.apple.com/download/all/> và tải bản đã pin
(`Xcode_27.3_Release_Candidate.xip`, SHA-256
`7307a3ab8971f034b243b66acec488dfa7d783c64338aed7f85bbd4236ee93b0` — kiểm
tra bằng `sha256sum`). Sau đó, trong WSL:

```sh
~/.local/xcbuild/bin/sdk-extract ~/Downloads/Xcode_27.3_Release_Candidate.xip ~/.local/xcbuild-sdk
```

(Hoặc chạy lại installer với `XCBUILD_XIP=/path/to/Xcode_*.xip` và nó làm
giúp bước 3–4.)

**4. Lắp shim devdir và kích hoạt:**

```sh
bash ~/.local/xcbuild/share/xcbuild/tools/toolchain-shim/assemble-devdir.sh \
  ~/.local/xcbuild-sdk ~/.local/xcbuild-devdir ~/.local/xcbuild/share/xcbuild \
  ~/.local/xcbuild/bin/shim/toolchain-shim
```

Export `DEVELOPER_DIR` cho shell (thêm dòng tương tự vào rc file để giữ
lâu dài — `~/.bashrc`/`~/.zshrc` với bash/zsh, hoặc
`set -gx DEVELOPER_DIR ~/.local/xcbuild-devdir` trong
`~/.config/fish/config.fish` với fish):

```sh
export DEVELOPER_DIR=~/.local/xcbuild-devdir
```

**5. Kiểm tra cài đặt:**

```sh
xcbuild -version        # expect: Xcode 27.3 / Build version 27C47
xcbuild -showsdks       # expect: iOS 27.3 -sdk iphoneos27.3 (among others)
xcrun --show-sdk-path --sdk iphoneos
```

### Windows (Scoop + WSL)

Gói Scoop chỉ cài một launcher; binary thật nằm trong WSL.

**1. Cài phần Linux trước** — mở distro WSL (Arch) và chạy bước 1–4 ở trên
(lệnh `curl | bash`, extract SDK, lắp devdir).

**2. Cài launcher Windows** (PowerShell):

```powershell
scoop install https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scoop/xcbuild.json
```

**3. Trỏ launcher vào shim devdir** — đặt một lần trong PowerShell profile
để mọi terminal mới kế thừa (launcher chuyển tiếp vào WSL):

```powershell
$env:DEVELOPER_DIR = "/home/<your-wsl-user>/.local/xcbuild-devdir"
```

**4. Kiểm tra** trong terminal PowerShell mới:

```powershell
xcbuild -version        # expect: Xcode 27.3 / Build version 27C47
xcbuild -showsdks
```

Launcher tự chuyển `DEVELOPER_DIR` và các biến ký `XCBUILD_*` vào WSL. Nếu
distro của bạn không tên `Arch`, đặt `XCBUILD_WSL_DISTRO=<name>` trước.
Manifest theo `master.zip` (không pin hash), nên `scoop update xcbuild` luôn
lấy commit mới nhất.

> SDK Apple đã extract thuộc license Xcode của Apple (dùng cá nhân/nghiên
> cứu). Không bao giờ phân phối lại SDK, file `.xip`, chứng chỉ, provisioning
> profile hay mật khẩu.

Hướng dẫn đầy đủ từ đầu (gồm CocoaPods và Flutter SDK):
[`docs/WSL-SETUP.md`](https://github.com/thinhphoenix/xcbuild/blob/master/docs/WSL-SETUP.md).

## Cách dùng

```sh
# Build a workspace (unsigned)
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Debug CODE_SIGNING_ALLOWED=NO ARCHS=arm64

# Archive, then export a signed .ipa
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Release archive \
  -archivePath ~/Archives/Example
xcbuild -exportArchive -archivePath ~/Archives/Example \
  -exportPath ~/Export -exportOptionsPlist ExportOptions.plist

# Query surface (xcodebuild-compatible, exit codes 64/65/66)
xcbuild -showsdks
xcbuild -list -json
xcbuild -showBuildSettings -json
xcbuild -showdestinations
xcrun --show-sdk-path --sdk iphoneos
codesign --verify --deep Example.app
```

Chất liệu ký được cung cấp qua `.p12` (`--keychain` hoặc
`XCBUILD_CODESIGN_P12` + `XCBUILD_CODESIGN_P12_PASSWORD`), identity `-` cho
ad-hoc, hoặc `XCBUILD_CODESIGN_IDENTITY`; provisioning profile qua
`XCBUILD_PROVISIONING_PROFILE` hoặc ExportOptions. Xem
`todos/PHASE-8-CODESIGN-IPA.md`.

## Hỗ trợ / giới hạn

Hỗ trợ: ObjC/C, Swift (Swift Linux 6.4.4 khớp SDK đã pin), Capacitor 7.6.11,
React Native 0.89.0, Flutter 3.50.3 — build `.app` không ký, `archive`,
export `.ipa` có ký với entitlements/CMS.

Giới hạn (chi tiết trong [`docs/MAINTENANCE.md`](https://github.com/thinhphoenix/xcbuild/blob/master/docs/MAINTENANCE.md)):

- Không có iOS Simulator (cần macOS); không debug trên thiết bị.
- `actool`/`ibtool` là placeholder bật bằng env — storyboard và asset catalog
  sẽ trống cho đến khi có implementation thật.
- Chưa hỗ trợ Swift Package Manager; `codesign` chỉ xử lý Mach-O thin.
- Flutter chỉ Debug được (AOT `gen_snapshot` là binary Mach-O).

## Build từ source

```sh
git clone https://github.com/thinhphoenix/xcbuild ~/src/xcbuild
cd ~/src/xcbuild
cmake -Bbuild -G Ninja
cmake --build build
ctest --test-dir build   # 55/55
cargo build --release --manifest-path tools/toolchain-shim/Cargo.toml
cargo build --release --manifest-path tools/sdk-extract/Cargo.toml
```

Yêu cầu: CMake + Ninja, clang/lld, libpng/libxml2/zlib, Rust (rustup),
Ruby + CocoaPods (user không phải root) để sinh fixture. Google Test chỉ cần
để chạy unit test (`pacman -S gtest`, `apt install libgtest-dev`); không có
thì `cmake` in thông báo và bỏ qua test. Xem
[`docs/WSL-SETUP.md`](https://github.com/thinhphoenix/xcbuild/blob/master/docs/WSL-SETUP.md)
để có hướng dẫn đầy đủ.

Giữ C++ core (chỉ sửa tương thích); các component lâu dài mới — SDK extractor,
toolchain shim, `codesign` — là Rust trong `tools/`.

## Bố cục repository

| Đường dẫn | Nội dung |
|---|---|
| `Libraries/` | xcbuild C++ core (driver, parse pbxproj/xcworkspace/xcscheme, executor, spec) |
| `tools/sdk-extract/` | Rust extractor `.xip` → devdir (xar/pbzx/odc cpio) |
| `tools/toolchain-shim/` | Rust multicall shim (dịch clang/ld64.lld, swiftc, codesign, ditto, plutil…) + lắp devdir |
| `tests/fixtures/` | Mẫu đã pin: HelloObjC, HelloSwift, CapacitorHello, ReactNativeHello, FlutterHello |
| `scripts/` | `acceptance.sh` (ma trận), `install.sh`, `package-release.sh` |
| `docs/` | `WSL-SETUP.md`, `MAINTENANCE.md` |
| `site/` | Trang tài liệu Docusaurus (deploy lên GitHub Pages và Cloudflare Pages) |
| `todos/` | Kế hoạch và tiến độ từng phase (Phase 1–9, đã xong) |

## Ghi công

Dựa trên [xcbuild](https://github.com/facebook/xcbuild) của Facebook — công cụ
tương thích Xcode, tài liệu hoá và tái hiện quy trình build của Xcode, giấy
phép BSD (xem [`LICENSE`](https://github.com/thinhphoenix/xcbuild/blob/master/LICENSE)).
Mục tiêu của fork này là build iOS kiểu Xcode trên Linux; làm theo hướng
clean-room và không dùng code hay binary của công cụ khác.
