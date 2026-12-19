---
title: Cài đặt WSL
---

# Cài WSL từ đầu

Tái hiện đầy đủ môi trường build Linux (WSL2, Arch Linux) mà ma trận
acceptance (`scripts/acceptance.sh`) dùng. Mọi thứ diễn ra trong filesystem
của WSL — build từ `/mnt/c` rất chậm và làm hỏng hành vi symlink.

## Cài nhanh (curl / scoop)

Linux/WSL, một dòng (tải release tarball nếu có, không thì clone và build từ
source; cần git/cmake/ninja/clang/cargo cho đường fallback):

```sh
curl -fsSL https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scripts/install.sh | bash
```

Cài vào `~/.local/xcbuild` và link `xcbuild`/`xcodebuild`/`xcrun` vào
`~/.local/bin`. Đặt `XCBUILD_XIP=/path/to/Xcode_*.xip` để extract SDK và lắp
shim devdir luôn trong một lần. Bạn vẫn cần tự tải `.xip` đã pin bằng Apple ID
(xem bên dưới) — SDK không được phép phân phối lại.

Windows (PowerShell, qua [Scoop](https://scoop.sh)):

```powershell
scoop install https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scoop/xcbuild.json
```

Gói scoop chỉ là launcher: `xcbuild` trên Windows chuyển lệnh vào WSL (Arch)
tới bản cài Linux từ bước curl. Các env var được chuyển: `DEVELOPER_DIR`,
`XCBUILD_CODESIGN_*`, `XCBUILD_PROVISIONING_PROFILE`, `XCBUILD_*_PLACEHOLDER`;
đổi distro bằng `XCBUILD_WSL_DISTRO`. Manifest theo `master.zip` (không pin
hash), nên cài lại/cập nhật sẽ lấy commit mới nhất.

Đường thủ công bên dưới là tài liệu tham chiếu cho những gì installer làm.

## 1. Gói hệ thống

```sh
sudo pacman -S --needed base-devel cmake ninja git clang lld llvm \
  libpng libxml2 zlib pkgconf openssl ruby podman  # podman optional
sudo pacman -S --needed gtest   # unit tests only; optional, tests auto-skip if absent
rustup default stable   # Rust for the extractor + toolchain shim
```

CocoaPods cần user không phải root (nó từ chối chạy bằng root):

```sh
sudo useradd -m builder
su builder -c 'gem install --user-install cocoapods erb'
```

## 2. SDK Apple (tự tải Xcode .xip)

Tự tải bản Xcode đã pin bằng Apple ID của bạn (xem pin trong
`docs/MAINTENANCE.md`). Không bao giờ commit `.xip` hay cây đã extract.
Extract trên Linux bằng extractor Rust trong repo (xar -> pbzx -> Apple odc
cpio, xử lý hardlink theo first-carrier):

```sh
cd ~/src/xcbuild
cargo build --release --manifest-path tools/sdk-extract/Cargo.toml
tools/sdk-extract/target/release/sdk-extract \
  ~/Downloads/Xcode_27.3_Release_Candidate.xip ~/spike/devdir-rust
```

Kiểm tra SHA-256 của `.xip` với pin trong `docs/MAINTENANCE.md` trước khi
extract.

Cách gọn hơn (extract + assemble shim developer dir trong một lệnh):

```sh
./build/xcbuild extract \
  ~/Downloads/Xcode_27.3_Release_Candidate.xip --devdir ~/spike/devdir-shim
```

## 3. Swift 6.4.4 Linux toolchain

SDK Xcode 27.3 được build bằng Apple Swift 6.4.4; frontend mã nguồn mở từ
chối phiên bản khác ("this SDK is not supported by the compiler"). Cài bản
Linux khớp vào home của builder:

```sh
# https://www.swift.org/download/ — swift-6.4.4-RELEASE-ubuntu24.04
tar xzf swift-6.4.4-RELEASE-ubuntu24.04.tar.gz -C ~/swift-6.4.4-RELEASE-ubuntu24.04 --strip-components=1
```

## 4. Build xcbuild và shim toolchain

```sh
cd ~/src/xcbuild
cmake -Bbuild -G Ninja
cmake --build build
ctest --test-dir build   # expect 55/55

cargo build --release --manifest-path tools/toolchain-shim/Cargo.toml
tools/toolchain-shim/assemble-devdir.sh ~/spike/devdir-rust ~/spike/devdir-shim
```

`assemble-devdir.sh` link SDK đã extract vào một `DEVELOPER_DIR` shim, nơi
toolchain `usr/bin` chỉ chứa multicall shim Linux (`clang`, `ld`, `libtool`,
`plutil`, `swiftc`, `codesign`, `ditto`, ...) — các tool Mach-O đã extract
không bao giờ được che khuất tool Linux. Kiểm tra nhanh:

```sh
DEVELOPER_DIR=~/spike/devdir-shim ./build/xcbuild -version
DEVELOPER_DIR=~/spike/devdir-shim ./build/xcbuild -showsdks
~/spike/devdir-shim/Toolchains/XcodeDefault.xctoolchain/usr/bin/xcrun \
  --show-sdk-path --sdk iphoneos
```

## 5. Workspace fixture (sinh ra, gitignored)

`generate.sh` của mỗi fixture tạo lại mẫu trên Linux:
`tests/fixtures/HelloObjC`, `HelloSwift` (project commit sẵn, acceptance copy),
`CapacitorHello`, `ReactNativeHello`, `FlutterHello` (sinh ra: Capacitor cần
node + CocoaPods; RN cần node; Flutter cần Flutter SDK đã pin trên PATH —
`flutter precache --ios` tải engine). `scripts/acceptance.sh` sinh những gì
còn thiếu dưới `~/work`.

## 6. Chạy acceptance

```sh
su builder -c 'export DEVELOPER_DIR=/root/spike/devdir-shim; \
  bash ~/src/xcbuild/scripts/acceptance.sh --clean'
```

`--clean` xoá DerivedData của từng mẫu trước (regression môi trường sạch).
Kết quả đã ghi của lần chạy Phase 9: cả năm mẫu PASS mọi stage (build không
ký, archive, export có ký, verify chữ ký, và kiểm tra nội dung từng mẫu).
Xem `todos/PHASE-9-HARDENING-DOCS.md`.
