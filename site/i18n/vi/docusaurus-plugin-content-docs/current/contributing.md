---
title: Đóng góp
---

# Đóng góp

Đây là bản fork của xcbuild của Facebook, được duy trì tại
[thinhphoenix/xcbuild](https://github.com/thinhphoenix/xcbuild), tập trung build
dự án iOS trên Linux (và WSL). Đóng góp được hoan nghênh: mở issue khi gặp vấn
đề, và pull request cũng rất tốt.

## Bắt đầu

Để hiểu xcbuild, đọc phần tổng quan kỹ thuật bên dưới. Mỗi library được tài
liệu hoá trong thư mục `Headers` của nó, cả tài liệu module lẫn API.

## Build và test

C++ core build bằng CMake + Ninja (compiler C++11 bất kỳ):

```sh
cmake -B build -G Ninja
cmake --build build
ctest --test-dir build
```

Các component Rust dưới `tools/` build bằng cargo:

```sh
cargo build --release --manifest-path tools/toolchain-shim/Cargo.toml
cargo build --release --manifest-path tools/sdk-extract/Cargo.toml
```

Để build thật dự án iOS trên Linux, bạn còn cần SDK Xcode đã extract và shim
toolchain đã lắp thành `DEVELOPER_DIR`; xem
[`docs/WSL-SETUP.md`](https://github.com/thinhphoenix/xcbuild/blob/master/docs/WSL-SETUP.md)
và
[`docs/MAINTENANCE.md`](https://github.com/thinhphoenix/xcbuild/blob/master/docs/MAINTENANCE.md).

`scripts/acceptance.sh` build mọi mẫu đã pin (ObjC, Swift, Capacitor, React
Native, Flutter) không ký rồi archive + export `.ipa` đã ký;
`scripts/install.sh` cài release tarball hoặc build từ source.

## Tổng quan

Để xcbuild hữu ích hơn một build tool đơn thuần, nó được làm thành tập hợp
các library. Mỗi library có header trong `Headers` và `PrivateHeaders`,
source trong `Sources`, unit test trong `Tests`. Dưới `Tools` (nay là
`tools/`) là các executable dùng các library của xcbuild, gồm chính `xcbuild`.

Thành phần dùng chung:

 - `ext`: Các mở rộng thư viện chuẩn từ tương lai.
 - `plist`: Đọc, ghi và model property list ASCII, binary, XML.
 - `libutil`: Tiện ích chung và abstraction nền tảng.
 - `process`: Khởi chạy process và abstraction tham số.
 - `graphics`: Load ảnh, chuyển màu, serialize.

Thành phần build:

 - `ninja`: Sinh file build Ninja.
 - `dependency`: Parse dependency info từ nhiều tool.
 - `pbxsetting`: Parse build setting, level và resolve.
 - `xcsdk`: Load platform, SDK và toolchain có trong developer root.
 - `pbxspec`: Parse build setting, tool, file type thành cấu trúc strongly-typed.
 - `pbxproj`: Parse project file thành cấu trúc strongly-typed.
 - `xcworkspace`: Parse workspace thành cấu trúc strongly-typed.
 - `xcscheme`: Parse scheme thành cấu trúc strongly-typed.
 - `builtin`: Tool tích hợp dùng khi build, như copy file và validation.
 - `pbxbuild`: Thực hiện build. Gồm nhiều thành phần con:
   - `Build`: Context cấp cao cho scheme, target và action của một build.
   - `Target`: Tạo môi trường và setting cho mỗi target.
   - `Phase`: Implement các build phase (compile, link, copy, ...).
   - `Tool`: Implement tool để sinh command line invocation.
 - `xcformatter`: Định dạng build log.
 - `xcexecution`: Engine thực thi build.
 - `xcdriver`: Parse command line option và điều khiển build.

Thành phần asset:

 - `xcassets`: Parse asset catalog thành cấu trúc strongly-typed.
 - `libbom`: Đọc/ghi BOM archive chuẩn.
 - `libcar`: Đọc/ghi asset archive trong BOM.
 - `acdriver`: Parse option dòng lệnh và compile asset catalog.

Tooling Linux (không thuộc xcbuild gốc):

 - `tools/toolchain-shim`: Trình bày các build tool Apple (clang, ld, libtool,
   plutil, codesign, ...) dựa trên clang/lld/LLVM Linux và Swift toolchain, để
   dự án Xcode nguyên bản build được trên Linux.
 - `tools/sdk-extract`: Extract `.xip` của Xcode thành cây SDK dùng được.
 - `Specifications/`: Các mô tả tool `.xcspec` mà driver đọc.
 - `patches/`: Patch tương thích tối thiểu cho pod bên thứ ba, được xcbuild
   tự áp lúc build (hoặc bằng
   `scripts/apply-patches.sh <project-root>`).

## Phong cách

C++ có thể phức tạp, nên xcbuild cố bám một tập con hợp lý, mô phỏng Swift,
Rust và các ngôn ngữ hiện đại khác. Ưu tiên cấu trúc và class bất biến. Ưu
tiên truyền const reference, tránh non-const reference. Hạn chế template khi
có thể. Không dùng exception và RTTI.

## Quy tắc ứng xử

Xem [`CODE_OF_CONDUCT.md`](https://github.com/thinhphoenix/xcbuild/blob/master/CODE_OF_CONDUCT.md).
Khi tham gia, bạn được kỳ vọng tuân theo.

## License

Khi đóng góp cho xcbuild, bạn đồng ý đóng góp của mình được cấp phép theo
giấy phép BSD của nó (xem [`LICENSE`](https://github.com/thinhphoenix/xcbuild/blob/master/LICENSE)).
