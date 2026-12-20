---
title: Ký ứng dụng
---

# Ký và export IPA

`codesign` shim (Rust) ký binary Mach-O thin 64-bit trên Linux; không có Keychain,
nên chứng chỉ và profile đến từ file/biến môi trường.

## Chứng chỉ và identity

```sh
xcbuild ... CODE_SIGN_IDENTITY="Apple Development" \
  OTHER_CODE_SIGN_FLAGS="--keychain certificate.p12"
```

hoặc qua môi trường:

| Biến | Ý nghĩa |
|---|---|
| `XCBUILD_CODESIGN_P12` | Chứng chỉ `.p12` (kèm private key) |
| `XCBUILD_CODESIGN_P12_PASSWORD` | Mật khẩu của `.p12` |
| `XCBUILD_CODESIGN_IDENTITY` | Identity dùng để ký (mặc định `-`, ad-hoc) |
| `XCBUILD_PROVISIONING_PROFILE` | `.mobileprovision` dùng khi export |

## Export archive

```sh
xcbuild -workspace Example.xcworkspace -scheme Example \
  -sdk iphoneos -configuration Release archive -archivePath ~/Archives/Example

xcbuild -exportArchive -archivePath ~/Archives/Example \
  -exportPath ~/Export -exportOptionsPlist ExportOptions.plist
```

`ExportOptions.plist` hỗ trợ key `method` (`app-store-connect`, `release-testing`,
`enterprise`, `debugging`, và tên cũ) cùng các tuỳ chọn ký như `teamID`,
`signingCertificate`, `provisioningProfiles`. File `.ipa` export ra chứa app đã
ký với entitlements và provisioning profile nhúng bên trong.

## Kiểm tra

```sh
codesign --verify --deep --strict Payload/Example.app
codesign -d --entitlements :- Payload/Example.app
```

## Chế độ placeholder

`XCBUILD_CODESIGN_PLACEHOLDER=1` giữ hành vi no-op cũ cho luồng chỉ cần build
xong (ví dụ bước assemble của Flutter). Không đặt biến thì ký thật là mặc định.
