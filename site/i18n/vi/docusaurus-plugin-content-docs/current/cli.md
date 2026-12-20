---
title: Tham chiếu CLI
---

# Tham chiếu CLI

## xcbuild (tương thích xcodebuild)

```sh
xcbuild [action] [options] [KEY=VALUE ...]
```

- Cặp `KEY=VALUE` override build setting với độ ưu tiên cao nhất.
- `-project <path>` hoặc `-workspace <path>`, kèm `-scheme`, `-target` hoặc
  `-alltargets`, chọn thứ cần build.
- `-configuration <name>`, `-sdk <sdk>`, `-arch <arch>`, `-xcconfig <path>`,
  `-destination <spec>` đặt ngữ cảnh build.
- `-derivedDataPath <dir>` và `-archivePath <dir>` đổi nơi xuất sản phẩm.
- `-json` để action truy vấn in JSON.
- `-quiet`, `-verbose`, `-dryrun`, `-hideShellScriptEnvironment` ảnh hưởng log.

Action: `build` (mặc định), `clean`, `archive` được implement. `install`,
`test`, `analyze` được parser chấp nhận nhưng chưa implement trên Linux
(không có thiết bị hay simulator).

Executor và formatter:

- `-executor ninja|simple` — Ninja là mặc định (ghi `build.ninja` rồi chạy
  Ninja); `simple` là executor chạy in-process.
- `-formatter <name>` — kiểu log build.
- `-generate` — chỉ sinh file Ninja (dùng nội bộ bởi rule regenerate của Ninja).

Action truy vấn (đều tương thích xcodebuild):

```sh
xcbuild -showsdks
xcbuild -showdestinations
xcbuild -list [-json]
xcbuild -showBuildSettings [-json]
xcbuild -find <tool> [-sdk <sdk>]
xcbuild -version
```

Export:

```sh
xcbuild -exportArchive -archivePath <archive> -exportPath <dir> \
  -exportOptionsPlist ExportOptions.plist
```

License và trợ giúp: `-help`, `-usage`, `-license`.

## xcrun

Tìm tool trong SDK/toolchain rồi chạy:

```sh
xcrun --show-sdk-path --sdk iphoneos
xcrun --show-sdk-version --sdk iphoneos
xcrun -find clang
xcrun --sdk iphoneos clang -c file.m -o file.o
```

Nó resolve qua `DEVELOPER_DIR` (hoặc developer root đã cấu hình), SDK và
toolchain được chọn, rồi tới `PATH`.

## codesign

Bản viết lại bằng Rust nhận các tuỳ chọn quen thuộc:

```sh
codesign -f -s - App.app            # ký ad-hoc
codesign -s "Apple Development" -f --keychain cert.p12 App.app
codesign --verify --deep --strict App.app
codesign -d --entitlements :- App.app
```

Nó ký binary Mach-O thin 64-bit, sinh `_CodeSignature/CodeResources`, nhúng
entitlements và hỗ trợ chữ ký CMS bằng chứng chỉ `.p12`.

## Biến môi trường

| Biến | Tác dụng |
|---|---|
| `DEVELOPER_DIR` | Developer root (SDK + shim toolchain); bắt buộc khi build |
| `XCBUILD_CODESIGN_P12`, `XCBUILD_CODESIGN_P12_PASSWORD` | Chứng chỉ ký và mật khẩu |
| `XCBUILD_CODESIGN_IDENTITY` | Identity (mặc định `-`, ad-hoc) |
| `XCBUILD_PROVISIONING_PROFILE` | Provisioning profile khi export |
| `XCBUILD_ACTOOL_PLACEHOLDER`, `XCBUILD_IBTOOL_PLACEHOLDER`, `XCBUILD_CODESIGN_PLACEHOLDER` | `1` bật placeholder/no-op mode (có cảnh báo) |
| `XCBUILD_NINJA_JOBS` | Giới hạn song song của Ninja (`-j N`), ví dụ `2` trên VM WSL nhỏ |
| `XCBUILD_CCACHE` | `0` tắt ccache wrapper |
| `XCBUILD_INCREMENTAL`, `XCBUILD_INCREMENTAL_DEBUG` | Điều khiển incremental của SimpleExecutor |
| `XCBUILD_AUTO_PATCH`, `XCBUILD_APPLY_PATCHES` | Tắt/thay bước tự áp compatibility patch |
| `XCBUILD_SWIFT_WHOLE_MODULE` | `all` build Swift target như whole module (workaround lỗi link per-file) |
| `XCBUILD_LD64` | Override linker |
| `XCBUILD_MACRO_PLUGIN_DIR` | Thư mục thêm chứa macro plugin Linux |
| `XCBUILD_CACHE_DIR` | Thư mục cache artifact của shim (mặc định `~/.cache/xcbuild/shim`) |
| `HERMES_CLI_PATH` | `hermesc` Linux cho script bundling của React Native |
