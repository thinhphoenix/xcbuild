---
title: Xử lý sự cố
---

# Xử lý sự cố

## WSL treo hoặc không phản hồi trong lúc build

Compile Swift/C++ lớn có thể làm cạn VM WSL (mặc định: 50% RAM máy, tối đa 8GB,
swap 25%). Triệu chứng: lệnh treo với `Wsl/Service/WSAETIMEOUT` và `vmmemWSL`
commit đúng bằng dung lượng VM.

- Giới hạn song song: `XCBUILD_NINJA_JOBS=2` (hoặc `1`).
- Thêm swap trong `%USERPROFILE%\.wslconfig`:

  ```ini
  [wsl2]
  memory=8GB
  swap=8GB
  ```

  rồi `wsl --shutdown`.
- Phục hồi VM treo: kill các process `wsl.exe` kẹt và chạy `wsl --shutdown`.

## Build rất chậm hoặc hành xử lạ

Build trong filesystem WSL (`~/src/...`, `~/...`), không trên `/mnt/c`: filesystem
9p chậm và thay đổi hành vi symlink/quyền. Đường dẫn cũ bị nhúng vào script sinh ra
(ví dụ `expo-configure-project.sh` chứa `/mnt/c/...`) được `scripts/apply-patches.sh`
tự sửa.

## `'...-Swift.h' file not found` / `could not build Objective-C module`

Script phase của CocoaPods (`Copy generated compatibility header`) copy
`DerivedSources/<Module>-Swift.h` vào thư mục `Swift Compatibility Header` của
product. xcbuild khai báo header đó là input thật của script, nhưng cây derived-data
bị build dở dang vẫn có thể để header rỗng:

```sh
rm -rf ~/Library/Developer/Xcode/DerivedData/<App>-<hash>
```

rồi build lại.

## `cannot execute binary file` ở bước Hermes

Script bundling của React Native chọn `hermesc` bản macOS (Mach-O). Trỏ sang bản
Linux của npm package:

```sh
xcbuild ... HERMES_CLI_PATH=$PWD/node_modules/hermes-compiler/hermesc/linux64-bin/hermesc
```

## Lỗi Swift photo/notification sau khi import module Expo

Module Swift 6 `ExpoModulesCore` thay đổi cách Clang importer định kiểu một số
handler khi import từ target Swift 5; `patches/` chứa các fix bridge và xcbuild
tự áp dụng. Nếu patch không còn áp được, script fail rõ ràng - chạy tay để xem lý do:

```sh
bash ~/.local/xcbuild/share/xcbuild/scripts/apply-patches.sh <project-root>
```

Đặt `XCBUILD_AUTO_PATCH=0` để bỏ qua bước này cho một lần build.

## ccache không bao giờ hit

Clang modules cần depend mode và sloppiness `modules` của ccache; shim tự đặt
`CCACHE_DEPEND=1` và `CCACHE_SLOPPINESS=modules`. Compile Swift không qua ccache.
Kiểm tra bằng `ccache -s` (hits/misses) và so sánh với `XCBUILD_CCACHE=0`.

## Ninja báo `multiple rules generate ...`

Đó là đồ thị build không nhất quán (hai target hoặc script phase cùng ghi một output).
xcbuild hiện tại dedupe các trường hợp này; nếu gặp lại trên bản cài cũ, hãy cập nhật xcbuild.

## Swift runtime abort trên máy với thông báo actor-isolation

Swift runtime Linux bật kiểm tra actor-isolation động mà toolchain Apple không bật;
shim tắt chúng cho Swift 6 language mode. Sau khi đổi shim, xoá object của target bị
ảnh hưởng để compile lại (xem [Bảo trì](./maintenance.md#incremental-builds)).
