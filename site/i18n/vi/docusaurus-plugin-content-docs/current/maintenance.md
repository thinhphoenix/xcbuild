---
title: Giới hạn và bảo trì
---

# Giới hạn, phiên bản pin và bảo trì

## Giới hạn đã biết

- **Không có iOS Simulator.** Simulator cần macOS; không có run/test trên
  simulator. SDK simulator vẫn được liệt kê bởi `-showsdks` và
  `-showdestinations` (chỉ destination chung), và build cho thiết bị dùng
  override `ARCHS=arm64` vì `ld64.lld` xử lý sai relocation ObjC arm64e ở một
  số object của pod.
- **`actool` / `ibtool` là placeholder.** Biên dịch `.car` và `.nib` thật là
  định dạng độc quyền của Apple và chưa được implement. Với
  `XCBUILD_ACTOOL_PLACEHOLDER=1` / `XCBUILD_IBTOOL_PLACEHOLDER=1`, shim phát
  ra output placeholder rỗng (cảnh báo rõ ràng lúc build) để build hoàn tất;
  UI storyboard và asset catalog trong app sẽ trống. Không đặt env var thì
  tool fail rõ ràng, không bao giờ âm thầm ghi output sai.
- **`codesign` chỉ ký Mach-O thin 64-bit.** Binary fat/universal bị từ chối
  với lỗi rõ ràng. Đã implement: ký ad-hoc và bằng chứng chỉ (`.p12`, CMS
  qua openssl), entitlements, sinh CodeResources, `--verify`;
  `XCBUILD_CODESIGN_PLACEHOLDER=1` giữ chế độ no-op cũ cho luồng chỉ cần
  build xong (ví dụ bước assemble của Flutter tool).
- **Chưa hỗ trợ Swift Package Manager** (xcbuild không có SPM resolver). Vì
  vậy template Flutter tắt SPM và dùng CocoaPods; project thuần SPM (các
  phiên bản Capacitor/RN mới hơn) nằm ngoài phạm vi các fixture đã pin.
- **Flutter chỉ Debug.** Snapshot AOT cho Profile/Release cần
  `gen_snapshot_arm64`, binary Mach-O không chạy được trên Linux. Build
  Debug (kernel snapshot qua Dart frontend server) thì được.
- **Hermes bundle cần hermesc bản Linux**: truyền
  `HERMES_CLI_PATH=<ws>/node_modules/hermes-compiler/hermesc/linux64-bin/hermesc`
  như build-setting override (script của RN ưu tiên binary macOS).
- Ký khi export được điều khiển bằng env trên Linux
  (`XCBUILD_CODESIGN_P12`, `XCBUILD_CODESIGN_IDENTITY`,
  `XCBUILD_PROVISIONING_PROFILE`); xem `todos/PHASE-8-CODESIGN-IPA.md`.
  Không có Keychain.
- Thẩm mỹ: SDK có thể hiện hai lần ở `-showsdks` (entry alias trùng từ cây
  đã extract).

## Executor và compiler cache

- Executor mặc định là **Ninja executor** (`-executor simple` chọn
  `SimpleExecutor` cũ chạy in-process). xcbuild ghi `build.ninja` (và một
  file cho mỗi target) trong thư mục intermediates của derived data rồi chạy
  `ninja -f build.ninja`. Output mà hai target hoặc script phase cùng sinh
  (ví dụ hai target privacy manifest ghi cùng một `.bundle`) được dedupe để
  namespace phẳng của Ninja chấp nhận; invocation bị trùng vẫn chạy với một
  phony output riêng.
- `XCBUILD_NINJA_JOBS=<count>` đặt độ song song `-j` của Ninja. Compile
  Swift và C++ có thể dùng hàng GB RAM mỗi cái, nên mặc định của Ninja (số
  CPU + 2) có thể làm cạn VM WSL nhỏ; giới hạn nó (ví dụ
  `XCBUILD_NINJA_JOBS=2` trên VM WSL 8 GB) khi build các pod Swift/C++ lớn.
- Script phase `Copy generated compatibility header` do CocoaPods sinh
  không khai báo input path; xcbuild thêm `DERIVED_SOURCES_DIR/<Module>-Swift.h`
  làm input thật của script đó khi output là
  `Swift Compatibility Header/<Module>-Swift.h`, để script chạy lại sau khi
  Swift header được sinh lại (hoặc bị xoá) thay vì để lại header compatibility
  cũ/rỗng.
- Toolchain shim bọc `clang`/`clang++` bằng `ccache` nếu có cài
  (`/usr/sbin/ccache`, `/usr/bin/ccache`, `/usr/local/bin/ccache`) và đặt
  `CCACHE_DEPEND=1` cùng `CCACHE_SLOPPINESS=modules` để các compile dùng
  Clang modules (`-fmodules`) cache được; đường dẫn VFS overlay do shim sinh
  được hash theo nội dung nên invocation giống nhau tạo command line giống
  nhau. Compile không đổi được tái sử dụng giữa các lần build sạch và các
  derived data khác nhau. Sloppiness `modules` của ccache không phát hiện
  mọi thay đổi trong trạng thái module ngầm, và compile Swift không qua
  ccache. Tắt bằng `XCBUILD_CCACHE=0`.

## Incremental builds

- `SimpleExecutor` bỏ qua invocation đã up-to-date: mọi output khai báo phải
  tồn tại, không cũ hơn mọi input khai báo, và được sinh bởi cùng command —
  signature trên tool, arguments, working directory và environment, ghi theo
  target trong `<TARGET_TEMP_DIR>/.xcbuild-invocation-signatures`. Auxiliary
  file (module map, xcconfig, response file) chỉ được ghi lại khi nội dung
  đổi, nên không còn làm invalidate công việc phía sau.
- `XCBUILD_INCREMENTAL=0` trả lại hành vi cũ (chạy mọi invocation);
  `XCBUILD_INCREMENTAL_DEBUG=1` log từng lần skip.
- Header dependency giới hạn ở input mà tool khai báo: simple executor không
  đọc depfile của compiler (đó là cơ chế của Ninja executor). Sửa header mà
  tool đọc nhưng không khai báo input có thể để lại output cũ; hãy dùng
  `XCBUILD_INCREMENTAL=0` hoặc build sạch khi cần.
- Signature bao invocation xcbuild tạo ra, không bao thứ shim cuối cùng exec:
  sau khi đổi hành vi shim (thêm flag, rewrite argument), object cũ không bị
  invalidate. Xoá object của target bị ảnh hưởng (hoặc build một lần với
  `XCBUILD_INCREMENTAL=0`) để chúng được compile lại với shim mới.

## Patch source bên thứ ba

`patches/*.patch` chứa các workaround tối thiểu cho source pod bên thứ ba mà
toolchain Swift Linux đã pin không compile được nguyên bản. xcbuild áp chúng
tự động lên project checkout trước khi load build graph: `BuildAction` tìm
`scripts/apply-patches.sh` cạnh prefix đã cài hoặc build directory và truyền
project root (thư mục gần nhất chứa `node_modules`, đi ngược từ working
directory). Script idempotent, fail rõ ràng nếu patch không còn áp được, và
cũng sửa các lệch cây/đường dẫn (layout `BSPatch` của expo-updates,
`HERMES_CLI_PATH` bản Linux, path `expo-configure-project.sh` cũ). Đặt
`XCBUILD_APPLY_PATCHES` để dùng script khác hoặc `XCBUILD_AUTO_PATCH=0` để bỏ
qua. `patches/README.md` liệt kê từng patch kèm hành vi toolchain cần nó.
Patch đầu tiên bridge completion handler của delegate `expo-notifications`,
mà Clang importer định kiểu `@Sendable (Int) -> Void` mỗi khi module Swift 6
`ExpoModulesCore` được import từ target Swift 5. Patch chỉ đổi input của
build — hành vi và ABI của app không đổi.

## Phiên bản đã pin

| Thành phần | Pin |
|---|---|
| Xcode (nguồn SDK) | 27.3 Release Candidate, `Xcode_27.3_Release_Candidate.xip`, SHA-256 `7307a3ab8971f034b243b66acec488dfa7d783c64338aed7f85bbd4236ee93b0` |
| Swift (Linux) | 6.4.4 (`swift-6.4.4-RELEASE-ubuntu24.04`), khớp Apple Swift của SDK |
| Flutter | 3.50.3 stable (Dart 3.14.3) |
| React Native | 0.89.0 (CLI 21.1.2, react 19.3.0) |
| Capacitor | 7.6.11 (bản major cuối dùng CocoaPods) |
| CocoaPods | 1.17.0 (gem hệ thống, user không root) |

## Ghi chú license SDK Apple

SDK/toolchain Xcode đã extract thuộc license Xcode của Apple (dùng
cá nhân/nghiên cứu). Không phân phối lại, và không bao giờ commit file `.xip`,
SDK đã extract, chứng chỉ `.p12`, provisioning profile hay mật khẩu vào repo.

## Quy trình nâng cấp (khi pin Xcode mới)

1. Tự tải `.xip` mới bằng Apple ID; kiểm SHA-256 với hash công bố và ghi pin
   mới vào bảng trên.
2. Extract lại bằng `tools/sdk-extract` vào devdir mới; không dùng lại devdir
   extract từ Xcode khác.
3. Lắp lại shim devdir (`tools/toolchain-shim/assemble-devdir.sh`). Nếu Swift
   của SDK đổi, cập nhật toolchain Swift Linux tương ứng — frontend từ chối
   SDK lệch, và shim `swiftc` suy ra `-resource-dir` từ đường dẫn SDK, nên
   cả hai phải đổi cùng nhau.
4. Đồng bộ lại `Specifications/` vào `Library/Xcode/Specifications/` của
   devdir đã extract nếu bạn đã sửa spec.
5. Build lại xcbuild + shim, chạy `ctest`, rồi chạy đầy đủ ma trận acceptance
   (`scripts/acceptance.sh --clean`) và ghi kết quả vào phase file đang làm
   trước khi commit.
